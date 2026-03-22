#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROBE_DIR="$SCRIPT_DIR/probe"
RESULTS_DIR="$SCRIPT_DIR/results"
TIMESTAMP="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
RUN_DIR="$RESULTS_DIR/raw/$TIMESTAMP"

# Defaults
ENV_FILTER=""
PROBE_FILTER=""
DO_BUILD=0
MOUNT_HOME=0

# --- Argument parsing ---
while [[ $# -gt 0 ]]; do
    case "$1" in
        --env)
            ENV_FILTER="$2"
            shift 2
            ;;
        --probe)
            PROBE_FILTER="$2"
            shift 2
            ;;
        --build)
            DO_BUILD=1
            shift
            ;;
        --mount-home)
            MOUNT_HOME=1
            shift
            ;;
        *)
            echo "Unknown argument: $1" >&2
            echo "Usage: $0 [--env FILTER] [--probe FILTER] [--build] [--mount-home]" >&2
            exit 1
            ;;
    esac
done

# --- Discover environments ---
# Each Dockerfile.{name} (excluding .base) defines an environment
ENVIRONMENTS=()
for dockerfile in "$SCRIPT_DIR"/Dockerfile.*; do
    name="${dockerfile##*Dockerfile.}"
    if [[ "$name" == "base" ]]; then
        continue
    fi
    if [[ -n "$ENV_FILTER" && "$name" != *"$ENV_FILTER"* ]]; then
        continue
    fi
    ENVIRONMENTS+=("$name")
done

if [[ ${#ENVIRONMENTS[@]} -eq 0 ]]; then
    echo "No environments found (filter: '${ENV_FILTER:-none}')" >&2
    exit 1
fi

# --- Discover probes ---
# All .sh files under probe/ except harness.sh
PROBES=()
while IFS= read -r probe_path; do
    # Get relative path from probe dir (e.g., send-keys/01-literal-text.sh)
    rel="${probe_path#$PROBE_DIR/}"
    # Strip .sh extension for probe name
    probe_name="${rel%.sh}"
    if [[ -n "$PROBE_FILTER" && "$probe_name" != *"$PROBE_FILTER"* ]]; then
        continue
    fi
    PROBES+=("$probe_name")
done < <(find "$PROBE_DIR" -name '*.sh' -not -name 'harness.sh' -type f | sort)

if [[ ${#PROBES[@]} -eq 0 ]]; then
    echo "No probes found (filter: '${PROBE_FILTER:-none}')" >&2
    exit 1
fi

echo "Environments: ${ENVIRONMENTS[*]}"
echo "Probes: ${PROBES[*]}"
echo "---"

# --- Build images if requested ---
if [[ "$DO_BUILD" -eq 1 ]]; then
    echo "Building base image: tcb-test-base"
    docker build -t tcb-test-base -f "$SCRIPT_DIR/Dockerfile.base" "$SCRIPT_DIR"

    for env_name in "${ENVIRONMENTS[@]}"; do
        # user-shell and user-tmux use the base image directly (with --mount-home)
        if [[ "$env_name" == "user-shell" || "$env_name" == "user-tmux" ]]; then
            echo "Skipping build for $env_name (uses base image with --mount-home)"
            continue
        fi
        echo "Building image: tcb-test-$env_name"
        docker build -t "tcb-test-$env_name" -f "$SCRIPT_DIR/Dockerfile.$env_name" "$SCRIPT_DIR"
    done
fi

# --- Prepare results directory ---
mkdir -p "$RUN_DIR"

# --- Run matrix ---
RESULT_FILES=()

for env_name in "${ENVIRONMENTS[@]}"; do
    for probe_name in "${PROBES[@]}"; do
        echo "Running: env=$env_name probe=$probe_name"

        # Determine the docker image
        if [[ "$env_name" == "user-shell" || "$env_name" == "user-tmux" ]]; then
            if [[ "$MOUNT_HOME" -eq 0 ]]; then
                echo "  SKIP: $env_name requires --mount-home"
                continue
            fi
            image="tcb-test-base"
        else
            image="tcb-test-$env_name"
        fi

        # Safe filename for result
        safe_name="${env_name}__${probe_name//\//_}"
        result_file="$RUN_DIR/${safe_name}.json"

        # Build docker run command
        docker_args=(
            docker run --rm
            -v "$PROBE_DIR:/opt/probe/scripts:ro"
            -e "PROBE_ENV=$env_name"
            -e "PROBE_NAME=$probe_name"
        )

        # Mount home directory for user-shell/user-tmux environments
        if [[ "$MOUNT_HOME" -eq 1 && ( "$env_name" == "user-shell" || "$env_name" == "user-tmux" ) ]]; then
            docker_args+=(-v "$HOME:/home/probeuser/host-home:ro")
        fi

        docker_args+=("$image" "/opt/probe/scripts/${probe_name}.sh")

        # Run and capture output
        set +e
        output=$("${docker_args[@]}" 2>&1)
        exit_code=$?
        set -e

        if [[ $exit_code -ne 0 ]]; then
            # Probe failed — record error entry
            echo "  FAIL (exit code $exit_code)"
            jq -n \
                --arg probe "$probe_name" \
                --arg env "$env_name" \
                --arg error "Probe exited with code $exit_code" \
                --arg output "$output" \
                '{
                    probe: $probe,
                    environment: $env,
                    status: "error",
                    error: $error,
                    raw_output: $output,
                    assumption_holds: null
                }' > "$result_file"
        elif [[ -z "$output" ]]; then
            # No output — record error entry
            echo "  FAIL (no output)"
            jq -n \
                --arg probe "$probe_name" \
                --arg env "$env_name" \
                '{
                    probe: $probe,
                    environment: $env,
                    status: "error",
                    error: "Probe produced no output",
                    raw_output: "",
                    assumption_holds: null
                }' > "$result_file"
        elif ! echo "$output" | jq empty 2>/dev/null; then
            # Malformed JSON — record error entry
            echo "  FAIL (malformed JSON)"
            jq -n \
                --arg probe "$probe_name" \
                --arg env "$env_name" \
                --arg output "$output" \
                '{
                    probe: $probe,
                    environment: $env,
                    status: "error",
                    error: "Probe output is not valid JSON",
                    raw_output: $output,
                    assumption_holds: null
                }' > "$result_file"
        else
            echo "  OK"
            echo "$output" > "$result_file"
        fi

        RESULT_FILES+=("$result_file")
    done
done

# --- Aggregate results ---
if [[ ${#RESULT_FILES[@]} -eq 0 ]]; then
    echo "No results to aggregate." >&2
    exit 0
fi

mkdir -p "$RESULTS_DIR"

jq -s \
    --arg timestamp "$TIMESTAMP" \
    '{
        timestamp: $timestamp,
        results: .
    }' "${RESULT_FILES[@]}" > "$RESULTS_DIR/matrix.json"

echo "---"
echo "Results written to: $RESULTS_DIR/matrix.json"
echo "Raw results in: $RUN_DIR"
echo "Total probes run: ${#RESULT_FILES[@]}"

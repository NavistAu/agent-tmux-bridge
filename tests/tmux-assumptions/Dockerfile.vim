FROM tcb-test-base
USER root
RUN apt-get update && apt-get install -y --no-install-recommends vim \
    && rm -rf /var/lib/apt/lists/*
USER probeuser
RUN echo "set-option -g default-command vim" > ~/.tmux.conf

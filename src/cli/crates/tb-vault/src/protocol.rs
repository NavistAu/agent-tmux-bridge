use serde::{Deserialize, Serialize};

/// A request from the CLI client to the vault daemon.
/// Serialised as `{"method": "Store", "params": { ... }}` (adjacently tagged).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "method", content = "params")]
pub enum Request {
    Store {
        name: String,
        value: String,
        panes: Vec<String>,
        ttl_secs: Option<u64>,
    },
    Capture {
        name: String,
        pane_id: String,
        pane_codeword: Option<String>,
        prompt: String,
        ttl_secs: Option<u64>,
    },
    Send {
        name: String,
        pane_id: String,
    },
    List,
    Purge {
        name: String,
    },
    PurgeAll,
    Redact {
        text: String,
    },
    Ping,
    Shutdown,
}

/// The top-level response sent back to the CLI client.
/// Serialised as `{"status": "Ok", ...}` or `{"status": "Error", ...}`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "status")]
pub enum Response {
    Ok {
        #[serde(skip_serializing_if = "Option::is_none")]
        data: Option<ResponseData>,
    },
    Error {
        message: String,
    },
}

impl Response {
    /// A bare success with no payload.
    pub fn ok() -> Self {
        Response::Ok { data: None }
    }

    /// A success carrying response data.
    pub fn ok_with(data: ResponseData) -> Self {
        Response::Ok { data: Some(data) }
    }

    /// An error response.
    pub fn error(msg: impl Into<String>) -> Self {
        Response::Error {
            message: msg.into(),
        }
    }
}

/// Payload variants that can accompany a successful response.
/// Untagged so the JSON shape is determined solely by the fields present.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum ResponseData {
    SecretList {
        secrets: Vec<SecretInfo>,
    },
    Redacted {
        text: String,
        count: u32,
        heuristic_count: u32,
    },
    Captured {
        name: String,
    },
    SecretNames {
        names: Vec<String>,
    },
}

/// Summary information about a single stored secret.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SecretInfo {
    pub name: String,
    pub panes: Vec<String>,
    pub ttl_secs: Option<u64>,
    pub age_secs: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_store_roundtrip() {
        let req = Request::Store {
            name: "api_key".into(),
            value: "sk-secret-123".into(),
            panes: vec!["%0".into(), "%1".into()],
            ttl_secs: Some(300),
        };
        let json = serde_json::to_string(&req).unwrap();
        let parsed: Request = serde_json::from_str(&json).unwrap();
        assert_eq!(req, parsed);
    }

    #[test]
    fn request_ping_roundtrip() {
        let req = Request::Ping;
        let json = serde_json::to_string(&req).unwrap();
        let parsed: Request = serde_json::from_str(&json).unwrap();
        assert_eq!(req, parsed);
    }

    #[test]
    fn request_redact_roundtrip() {
        let req = Request::Redact {
            text: "my password is hunter2".into(),
        };
        let json = serde_json::to_string(&req).unwrap();
        let parsed: Request = serde_json::from_str(&json).unwrap();
        assert_eq!(req, parsed);
    }

    #[test]
    fn response_ok_roundtrip() {
        let resp = Response::ok();
        let json = serde_json::to_string(&resp).unwrap();
        let parsed: Response = serde_json::from_str(&json).unwrap();
        assert_eq!(resp, parsed);
    }

    #[test]
    fn response_error_roundtrip() {
        let resp = Response::error("something went wrong");
        let json = serde_json::to_string(&resp).unwrap();
        let parsed: Response = serde_json::from_str(&json).unwrap();
        assert_eq!(resp, parsed);
    }

    #[test]
    fn response_redacted_roundtrip() {
        let resp = Response::ok_with(ResponseData::Redacted {
            text: "redacted output".into(),
            count: 1,
            heuristic_count: 2,
        });
        let json = serde_json::to_string(&resp).unwrap();
        let parsed: Response = serde_json::from_str(&json).unwrap();
        assert_eq!(resp, parsed);
    }
}

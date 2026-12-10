//! Types shared between the server and the Windows client.

use serde::{Deserialize, Serialize};

/// Liveness payload served by the server at `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub service: String,
}

impl Health {
    pub fn ok(service: &str) -> Self {
        Self {
            status: "ok".to_string(),
            service: service.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_roundtrips_through_json() {
        let health = Health::ok("retro-hub-server");
        let json = serde_json::to_string(&health).expect("serialize");
        let back: Health = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, health);
        assert_eq!(back.status, "ok");
    }
}

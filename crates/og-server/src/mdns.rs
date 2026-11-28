//! The Bonjour TXT record of the server (`_audiogridder._tcp`). `ui::advertise` registers it
//! with the system's mDNSResponder.

#[derive(Debug, Clone, PartialEq)]
pub struct ServiceInfo {
    pub id: i32,
    pub uuid: String,
    pub local_mode: bool,
    pub load: f32,
    pub version: String,
    pub port: u16,
    pub hostname: String,
}

impl ServiceInfo {
    pub fn txt_record(&self) -> String {
        let json = serde_json::json!({
            "ID": self.id,
            "UUID": self.uuid,
            "LM": self.local_mode,
            "LOAD": self.load,
            "V": self.version
        });
        format!("INFO={}", json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn h15_mdns_service_responder_broadcasts_info() {
        let info = ServiceInfo {
            id: 1,
            uuid: "12345678-1234-1234-1234-123456789abc".to_string(),
            local_mode: false,
            load: 15.5,
            version: "0.3.0-alpha".to_string(),
            port: 55057,
            hostname: "Studio-Mini".to_string(),
        };

        let txt = info.txt_record();
        assert!(txt.starts_with("INFO="));
        assert!(txt.contains("\"ID\":1"));
        assert!(txt.contains("\"UUID\":\"12345678-1234-1234-1234-123456789abc\""));
        assert!(txt.contains("\"LM\":false"));
        assert!(txt.contains("\"LOAD\":15.5"));
        assert!(txt.contains("\"V\":\"0.3.0-alpha\""));
    }
}

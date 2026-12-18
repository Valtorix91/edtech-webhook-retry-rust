use std::env;
use std::fmt;

use reqwest::blocking::Client;
use serde_json::{json, Value};

const BASE_URL: &str = "https://api.infrai.cc";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseDelivery {
    pub course_id: String,
    pub learner_id: String,
    pub deadline_day: i32,
    pub today_day: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryDecision {
    SendReminder,
    DeadlinePassed,
}

pub fn decide_delivery(input: &CourseDelivery) -> DeliveryDecision {
    if input.today_day < input.deadline_day {
        DeliveryDecision::SendReminder
    } else {
        DeliveryDecision::DeadlinePassed
    }
}

#[derive(Debug)]
pub enum InfraiError {
    MissingKey,
    Rejected(String),
    Transport(String),
}

impl fmt::Display for InfraiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingKey => write!(f, "INFRAI_API_KEY is required"),
            Self::Rejected(message) => write!(f, "Infrai rejected the request: {message}"),
            Self::Transport(message) => write!(f, "transport error: {message}"),
        }
    }
}

impl std::error::Error for InfraiError {}

pub struct InfraiClient {
    key: String,
    base_url: String,
}

impl InfraiClient {
    pub fn from_env() -> Result<Self, InfraiError> {
        let key = env::var("INFRAI_API_KEY").map_err(|_| InfraiError::MissingKey)?;
        Ok(Self { key, base_url: BASE_URL.to_string() })
    }

    fn request(&self, method: &str, path: &str, body: &str) -> Result<String, InfraiError> {
        if method.is_empty() || path.is_empty() || body.is_empty() || self.key.is_empty() {
            return Err(InfraiError::Transport("request is incomplete".to_string()));
        }
        let client = Client::new();
        let response = match method {
            "POST" => client.post(format!("{}{}", self.base_url, path)),
            "GET" => client.get(format!("{}{}", self.base_url, path)),
            "DELETE" => client.delete(format!("{}{}", self.base_url, path)),
            _ => return Err(InfraiError::Transport(format!("unsupported method: {method}"))),
        }
        .bearer_auth(&self.key)
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .map_err(|error| InfraiError::Transport(error.to_string()))?;
        let status = response.status();
        let text = response.text().map_err(|error| InfraiError::Transport(error.to_string()))?;
        if !status.is_success() {
            return Err(InfraiError::Rejected(format!("HTTP {status}: {text}")));
        }
        let envelope: Value = serde_json::from_str(&text)
            .map_err(|error| InfraiError::Transport(format!("invalid JSON response: {error}")))?;
        if envelope.get("ok").and_then(Value::as_bool) == Some(false) {
            return Err(InfraiError::Rejected(envelope.to_string()));
        }
        Ok(text)
    }

    pub fn create_queue(&self, name: &str) -> Result<String, InfraiError> {
        self.request("POST", "/v1/queue/create", &json!({"name": name}).to_string())
    }

    pub fn publish(&self, queue: &str, payload: &str) -> Result<String, InfraiError> {
        let payload: Value = serde_json::from_str(payload)
            .map_err(|error| InfraiError::Transport(format!("invalid payload JSON: {error}")))?;
        self.request("POST", "/v1/queue/publish", &json!({"queue": queue, "payload": payload}).to_string())
    }

    pub fn consume(&self, queue: &str) -> Result<String, InfraiError> {
        self.request("POST", "/v1/queue/consume", &json!({"queue": queue, "max_messages": 1}).to_string())
    }

    pub fn acknowledge(&self, queue: &str, message_id: &str) -> Result<String, InfraiError> {
        self.request("POST", "/v1/queue/ack", &json!({"queue": queue, "message_id": message_id}).to_string())
    }

    pub fn negative_acknowledge(&self, queue: &str, message_id: &str) -> Result<String, InfraiError> {
        self.request("POST", "/v1/queue/nack", &json!({"queue": queue, "message_id": message_id, "requeue": true}).to_string())
    }

    /// Deliver one leased reminder. Receivers must deduplicate by message ID.
    pub fn deliver_next(&self, queue: &str, url: &str) -> Result<(), InfraiError> {
        let response: Value = serde_json::from_str(&self.consume(queue)?)
            .map_err(|error| InfraiError::Transport(error.to_string()))?;
        let message = response.pointer("/data/items/0")
            .ok_or_else(|| InfraiError::Rejected("no reminder available".into()))?;
        let id = message.get("message_id").and_then(Value::as_str)
            .ok_or_else(|| InfraiError::Transport("missing message_id".into()))?;
        let delivered = (|| {
            let payload = message.get("payload")
                .ok_or_else(|| InfraiError::Transport("missing payload".into()))?;
            // Do not forward the Infrai API key to the reminder receiver.
            Client::builder().timeout(std::time::Duration::from_secs(30)).build()
                .map_err(|error| InfraiError::Transport(error.to_string()))?
                .post(url).header("Idempotency-Key", id).json(payload).send()
                .and_then(|response| response.error_for_status())
                .map_err(|error| InfraiError::Transport(error.to_string()))?;
            Ok(())
        })();
        match delivered {
            Ok(()) => { self.acknowledge(queue, id)?; Ok(()) }
            Err(error) => { self.negative_acknowledge(queue, id)?; Err(error) }
        }
    }

    pub fn register_webhook(&self, url: &str, events: &str, secret: &str) -> Result<String, InfraiError> {
        let events: Value = serde_json::from_str(events)
            .map_err(|error| InfraiError::Transport(format!("invalid events JSON: {error}")))?;
        self.request("POST", "/v1/account/webhooks/register", &json!({"url": url, "events": events, "secret": secret}).to_string())
    }

    pub fn delivery_history(&self, webhook_id: &str) -> Result<String, InfraiError> {
        self.request("GET", &format!("/v1/account/webhooks/deliveries/{webhook_id}"), "{}")
    }

    pub fn delete_queue(&self, queue: &str) -> Result<String, InfraiError> {
        self.request("DELETE", &format!("/v1/queue/delete/{queue}"), "{}")
    }

    pub fn delete_webhook(&self, id: &str) -> Result<String, InfraiError> {
        self.request("DELETE", &format!("/v1/account/webhooks/delete/{id}"), "{}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_acknowledges_success_and_requeues_failure() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        for (delivery_status, confirmation) in [(200, "ack"), (503, "nack")] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base_url = format!("http://{}", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                for step in 0..3 {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut request = Vec::new();
                    let mut buf = [0; 4096];
                    loop {
                        let n = stream.read(&mut buf).unwrap();
                        assert!(n > 0);
                        request.extend_from_slice(&buf[..n]);
                        if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                            let headers = String::from_utf8_lossy(&request[..end]);
                            let length: usize = headers.lines().find_map(|line| {
                                line.to_lowercase().strip_prefix("content-length:")
                                    .map(|v| v.trim().parse().unwrap())
                            }).unwrap_or(0);
                            if request.len() >= end + 4 + length { break; }
                        }
                    }
                    let request = String::from_utf8(request).unwrap();
                    let (status, body) = match step {
                        0 => {
                            assert!(request.starts_with("POST /v1/queue/consume "));
                            (200, r#"{"ok":true,"data":{"items":[{"message_id":"qmsg_12345678901234567890","payload":{"course_id":"rust-101"}}]}}"#)
                        }
                        1 => {
                            assert!(request.starts_with("POST /receiver "));
                            assert!(request.contains("rust-101"));
                            assert!(!request.contains("Bearer"));
                            (delivery_status, "{}")
                        }
                        _ => {
                            assert!(request.starts_with(&format!("POST /v1/queue/{confirmation} ")));
                            assert!(request.contains("qmsg_12345678901234567890"));
                            if confirmation == "nack" { assert!(request.contains("\"requeue\":true")); }
                            (200, r#"{"ok":true,"data":{}}"#)
                        }
                    };
                    write!(stream, "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                }
            });
            let client = InfraiClient { key: "test-key".into(), base_url: base_url.clone() };
            assert_eq!(client.deliver_next("test-queue", &format!("{base_url}/receiver")).is_ok(), delivery_status == 200);
            server.join().unwrap();
        }
    }

    #[test]
    fn reminder_is_sent_only_before_the_course_deadline() {
        let delivery = CourseDelivery {
            course_id: "rust-101".to_string(),
            learner_id: "learner-7".to_string(),
            deadline_day: 10,
            today_day: 9,
        };
        assert_eq!(decide_delivery(&delivery), DeliveryDecision::SendReminder);

        let mut after_deadline = delivery;
        after_deadline.today_day = 10;
        assert_eq!(decide_delivery(&after_deadline), DeliveryDecision::DeadlinePassed);
    }
}

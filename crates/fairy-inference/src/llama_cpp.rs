use std::{
    net::{Ipv4Addr, SocketAddrV4},
    path::Path,
    time::Duration,
};

use crate::{
    ChatRequest, Completion, EngineReadiness, InferenceError, LocalInference, openai::OpenAi,
};

pub(crate) struct LlamaCpp(OpenAi);

impl LlamaCpp {
    pub(crate) fn load(root: &Path) -> Result<Self, InferenceError> {
        let key = crate::read_credential(&root.join("api/llama-m1/key.txt"))?;
        Self::new(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 8080), &key)
    }

    fn new(address: SocketAddrV4, key: &str) -> Result<Self, InferenceError> {
        OpenAi::new(address, key, Duration::from_secs(180)).map(Self)
    }

    pub(crate) async fn readiness(&self) -> Result<EngineReadiness, InferenceError> {
        self.0.readiness().await
    }

    pub(crate) async fn discover_model(&self) -> Result<String, InferenceError> {
        let mut models = self.list_models().await?;
        if models.len() != 1 {
            return Err(InferenceError::ModelUnavailable);
        }
        let id = models.pop().ok_or(InferenceError::ModelUnavailable)?;
        if id.trim().is_empty() || id.chars().any(char::is_control) {
            return Err(InferenceError::ModelUnavailable);
        }
        Ok(id)
    }
}

impl LocalInference for LlamaCpp {
    async fn list_models(&self) -> Result<Vec<String>, InferenceError> {
        self.0.list_models().await
    }

    async fn complete(
        &self,
        model: &str,
        request: ChatRequest,
    ) -> Result<Completion, InferenceError> {
        self.0.complete_streamed(model, request).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::{SocketAddr, TcpListener},
        thread,
    };

    fn fixture(
        status: &'static str,
        response: &'static str,
    ) -> (LlamaCpp, thread::JoinHandle<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let SocketAddr::V4(address) = listener.local_addr().unwrap() else {
            panic!("expected IPv4");
        };
        let handle = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut headers = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                headers.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            write!(socket, "HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").unwrap();
            // A one-byte HTTP chunk also splits the multibyte letter in the SSE payload.
            for byte in response.as_bytes() {
                socket
                    .write_all(&[b'1', b'\r', b'\n', *byte, b'\r', b'\n'])
                    .unwrap();
            }
            socket.write_all(b"0\r\n\r\n").unwrap();
            (headers, String::from_utf8(body).unwrap())
        });
        (LlamaCpp::new(address, "fixture-key").unwrap(), handle)
    }

    fn request() -> ChatRequest {
        ChatRequest {
            prompt: "Halo".into(),
            history: Vec::new(),
            memory: Vec::new(),
        }
    }

    #[test]
    fn streamed_chat_preserves_utf8_and_uses_exact_id_without_reasoning() {
        let (backend, server) = fixture(
            "200 OK",
            concat!(
                "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"privat\"}}]}\r\n\r\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"hé\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"completion_tokens\":2}}\n\n",
                "data: [DONE]\n\n",
            ),
        );
        let result = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(backend.complete("fixture-exact-id", request()))
            .unwrap();
        assert_eq!(result.text, "hé");
        assert_eq!(result.completion_tokens, Some(2));
        let (headers, body) = server.join().unwrap();
        assert!(headers.starts_with("POST /v1/chat/completions "));
        assert!(headers.contains("authorization: Bearer fixture-key"));
        let body: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["model"], "fixture-exact-id");
        assert_eq!(body["stream"], true);
    }

    #[test]
    fn incomplete_stream_preserves_uncertain_state() {
        let (backend, server) = fixture(
            "200 OK",
            "data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n",
        );
        let result = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(backend.complete("fixture-exact-id", request()));
        assert!(matches!(result, Err(InferenceError::Uncertain)));
        server.join().unwrap();
    }

    #[test]
    fn readiness_distinguishes_loading_from_ready_without_bearer() {
        for (status, expected) in [
            ("503 Service Unavailable", EngineReadiness::Loading),
            ("200 OK", EngineReadiness::Ready),
        ] {
            let (backend, server) = fixture(status, "");
            let result = tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(backend.readiness());
            assert_eq!(result, Ok(expected));
            let (headers, _) = server.join().unwrap();
            assert!(headers.starts_with("GET /health "));
            assert!(!headers.contains("authorization:"));
        }
    }

    #[test]
    fn rejects_invalid_model_discovery() {
        for body in [
            r#"{"data":[]}"#,
            r#"{"data":[{"id":"a"},{"id":"b"}]}"#,
            r#"{"data":[{"id":" "}]}"#,
            r#"{"data":[{"id":"bad\nmodel"}]}"#,
        ] {
            let (backend, server) = fixture("200 OK", body);
            let result = tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(backend.discover_model());
            assert_eq!(result, Err(InferenceError::ModelUnavailable));
            let (headers, _) = server.join().unwrap();
            assert!(headers.starts_with("GET /v1/models "));
            assert!(headers.contains("authorization: Bearer fixture-key"));
        }
    }

    #[test]
    fn handles_discovery_auth_missing_route_and_invalid_json() {
        for (status, body, expected) in [
            ("401 Unauthorized", "", InferenceError::Authentication),
            ("404 Not Found", "", InferenceError::Status(404)),
            ("200 OK", "{", InferenceError::Protocol),
        ] {
            let (backend, server) = fixture(status, body);
            let result = tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(backend.discover_model());
            assert_eq!(result, Err(expected));
            server.join().unwrap();
        }
    }

    #[test]
    fn reasoning_and_tool_deltas_cannot_become_final_text() {
        let (backend, server) = fixture(
            "200 OK",
            concat!(
                "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"private\",\"tool_calls\":[{\"id\":\"proposal\"}]}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
                "data: [DONE]\n\n",
            ),
        );
        let result = tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(backend.complete("fixture", request()));
        assert!(matches!(result, Err(InferenceError::EmptyResponse)));
        server.join().unwrap();
    }
}

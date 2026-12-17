//! Synthetic loopback contract tests. No runtime support for a real gateway.
use super::*;
use crate::nine_router::{FAIRY_MODEL, TEXT_SCOPE, TextRoute, reviewed_payload, send_reviewed};
use fairy_core::hybrid::{
    DataClass, DispatchResult, ExternalConsent, ExternalQueue, ExternalRequest, LocalFallback,
    Mode, Provider, ProviderFailure, QueueError, Recovery, dispatch_next_async,
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener},
    thread,
};

fn exchange(status: &str, headers: &str, body: &str) -> (OpenAi, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let SocketAddr::V4(address) = listener.local_addr().unwrap() else {
        panic!("expected IPv4");
    };
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n{body}",
        body.len()
    );
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&mut socket);
        let mut request = String::new();
        let mut bytes = 0;
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                bytes = value.trim().parse().unwrap();
            }
            request.push_str(&line);
        }
        let mut payload = vec![0; bytes];
        reader.read_exact(&mut payload).unwrap();
        request.push_str(&String::from_utf8(payload).unwrap());
        socket.write_all(reply.as_bytes()).unwrap();
        request
    });
    (
        OpenAi::new(address, "synthetic-gateway-key", Duration::from_secs(3)).unwrap(),
        server,
    )
}

#[test]
fn discovery_and_non_streaming_chat_use_gateway_paths_and_exact_model() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let model = "fixture/text-model";
    let (client, server) = exchange("200 OK", "", r#"{"data":[{"id":"fixture/text-model"}]}"#);
    let req = client.client.get(format!("{}/models", client.base));
    let response = runtime
        .block_on(client.send::<ModelList>(req, false))
        .unwrap();
    assert_eq!(response.data[0].id, model);
    let request = server.join().unwrap().to_ascii_lowercase();
    assert!(request.starts_with("get /v1/models "));
    assert!(request.contains("authorization: bearer synthetic-gateway-key"));

    let (client, server) = exchange(
        "200 OK",
        "",
        r#"{"choices":[{"message":{"content":"mock answer"}}]}"#,
    );
    let req = client.client.post(format!("{}/chat/completions", client.base)).json(
        &serde_json::json!({"model": model, "stream": false, "messages": [{"role": "user", "content": "synthetic request"}]}),
    );
    let response = runtime
        .block_on(client.send::<serde_json::Value>(req, true))
        .unwrap();
    assert_eq!(response["choices"][0]["message"]["content"], "mock answer");
    assert!(response.get("usage").is_none());
    let request = server.join().unwrap();
    assert!(request.starts_with("POST /v1/chat/completions "));
    let wire: serde_json::Value = serde_json::from_str(request.lines().last().unwrap()).unwrap();
    assert_eq!(wire["model"], model);
    assert_eq!(wire["stream"], false);
}

#[test]
fn gateway_status_is_preserved_without_redirect_or_retry() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    for (status, headers, expected) in [
        ("401 Unauthorized", "", Error::Authentication),
        ("429 Too Many Requests", "", Error::Status(429)),
        ("503 Service Unavailable", "", Error::Uncertain),
        (
            "307 Temporary Redirect",
            "Location: http://127.0.0.1:1/other\r\n",
            Error::Status(307),
        ),
    ] {
        let (client, server) = exchange(status, headers, "{}");
        let req = client
            .client
            .post(format!("{}/chat/completions", client.base));
        assert_eq!(
            runtime.block_on(client.send::<serde_json::Value>(req, true)),
            Err(expected)
        );
        server.join().unwrap();
    }
}

#[test]
fn queued_consent_sends_the_reviewed_body_unchanged_to_loopback() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let route = TextRoute::default();
    let bytes = route.preview_payload("Sintetis").unwrap();
    let request = ExternalRequest {
        provider: Provider::NineRouter,
        destination: FAIRY_MODEL,
        scope: TEXT_SCOPE,
        payload: &bytes,
        data_class: DataClass::Public,
    };
    let mut queue = ExternalQueue::default();
    let now = Instant::now();
    queue
        .enqueue(ExternalConsent::approve(Mode::Hybrid, request, now).unwrap())
        .unwrap();
    let (client, gateway) = exchange(
        "200 OK",
        "",
        r#"{"model":"deepseek-v4.1-flash-1017","choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"OK"}}]}"#,
    );
    let result = runtime
        .block_on(dispatch_next_async(
            &mut queue,
            Mode::Hybrid,
            now,
            LocalFallback::Defer,
            |approved| async {
                let payload = reviewed_payload(Mode::Hybrid, &route, approved)?;
                send_reviewed(&client, &route, payload).await
            },
        ))
        .unwrap();
    assert!(
        matches!(result, Some(DispatchResult::Completed { provider: Provider::NineRouter, response }) if response.text == "OK")
    );
    let wire = gateway.join().unwrap();
    assert_eq!(wire.lines().last().unwrap().as_bytes(), bytes);
    assert!(queue.start_next(Mode::Hybrid, now).unwrap().is_none());

    let approved = ExternalConsent::approve(Mode::Hybrid, request, now)
        .unwrap()
        .authorize(Mode::Hybrid, request, now)
        .unwrap();
    assert_eq!(
        reviewed_payload(Mode::Offline, &route, approved),
        Err(ProviderFailure::InvalidRequestBeforeSubmit)
    );
}

#[test]
fn http_failures_choose_essential_recovery_or_lock_the_queue() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let route = TextRoute::default();
    let bytes = route.preview_payload("Fixture publik").unwrap();
    let request = ExternalRequest {
        provider: Provider::NineRouter,
        destination: FAIRY_MODEL,
        scope: TEXT_SCOPE,
        payload: &bytes,
        data_class: DataClass::Public,
    };
    for (status, body, expected) in [
        (
            "401 Unauthorized",
            "{}",
            ProviderFailure::AuthenticationRejected,
        ),
        ("429 Too Many Requests", "{}", ProviderFailure::RateLimited),
        ("200 OK", "{}", ProviderFailure::InvalidReadOnlyReply),
        (
            "503 Service Unavailable",
            "{}",
            ProviderFailure::OutcomeUnknown,
        ),
        (
            "200 OK",
            r#"{"model":"unexpected/model","choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"OK"}}]}"#,
            ProviderFailure::OutcomeUnknown,
        ),
    ] {
        let (client, server) = exchange(status, "", body);
        let now = Instant::now();
        let mut queue = ExternalQueue::default();
        for _ in 0..2 {
            queue
                .enqueue(ExternalConsent::approve(Mode::Hybrid, request, now).unwrap())
                .unwrap();
        }
        let result = runtime
            .block_on(dispatch_next_async(
                &mut queue,
                Mode::Hybrid,
                now,
                LocalFallback::Essential,
                |approved| async {
                    let payload = reviewed_payload(Mode::Hybrid, &route, approved)?;
                    send_reviewed(&client, &route, payload).await
                },
            ))
            .unwrap();
        let Some(DispatchResult::Failed {
            job,
            failure,
            recovery,
        }) = result
        else {
            panic!("fixture did not classify a failed submission");
        };
        assert_eq!(failure, expected);
        assert!(
            server
                .join()
                .unwrap()
                .starts_with("POST /v1/chat/completions ")
        );
        if expected == ProviderFailure::OutcomeUnknown {
            assert_eq!(recovery, Recovery::Reconcile);
            assert!(matches!(
                queue.start_next(Mode::Hybrid, now),
                Err(QueueError::ReconciliationRequired)
            ));
            queue.reconcile(job).unwrap();
            assert!(queue.start_next(Mode::Hybrid, now).unwrap().is_none());
        } else {
            assert_eq!(
                recovery,
                Recovery::UseLocal(fairy_core::hybrid::LocalRoute::Deterministic)
            );
            assert!(queue.uncertain_job().is_none());
        }
    }
}

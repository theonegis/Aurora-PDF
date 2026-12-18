use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

static TOKIO_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn tokio_runtime() -> &'static tokio::runtime::Runtime {
    TOKIO_RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("aurora-tokio")
            .build()
            .expect("failed to build Tokio runtime")
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalChatMessage {
    pub role: String,
    pub content: String,
    pub image_base64: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalChatRequest {
    pub request_id: String,
    pub kind: String, // "ollama" | "llamacpp"
    pub base_url: String,
    pub model: String,
    pub messages: Vec<LocalChatMessage>,
    pub system_prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalConnectionStatus {
    pub ok: bool,
    pub latency_ms: u64,
    pub models: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalStreamChunk {
    pub request_id: String,
    pub delta: String,
    pub done: bool,
    pub error: Option<String>,
    pub tokens_per_sec: Option<f64>,
}

/// Normalizes an Ollama or llama.cpp base URL without trailing slash.
pub fn normalize_base_url(base_url: &str) -> String {
    base_url.trim().trim_end_matches('/').to_string()
}

/// Lists available models from an Ollama or llama.cpp OpenAI-compatible server.
pub async fn list_local_llm_models(kind: String, base_url: String) -> Result<Vec<String>, String> {
    let status = test_local_llm_connection(kind, base_url).await?;
    if status.ok {
        Ok(status.models)
    } else {
        Err(status.message)
    }
}

/// Probes connectivity and discovers available models on Ollama or llama.cpp.
pub async fn test_local_llm_connection(
    kind: String,
    base_url: String,
) -> Result<LocalConnectionStatus, String> {
    let base = normalize_base_url(&base_url);
    if base.is_empty() {
        return Ok(LocalConnectionStatus {
            ok: false,
            latency_ms: 0,
            models: vec![],
            message: "服务地址不能为空".into(),
        });
    }

    let client = Client::builder()
        .timeout(Duration::from_secs(6))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败：{e}"))?;

    let started = Instant::now();
    let endpoint = if kind == "ollama" {
        format!("{base}/api/tags")
    } else if base.ends_with("/v1") {
        format!("{base}/models")
    } else {
        format!("{base}/v1/models")
    };

    let response = match client.get(&endpoint).send().await {
        Ok(res) => res,
        Err(err) => {
            return Ok(LocalConnectionStatus {
                ok: false,
                latency_ms: started.elapsed().as_millis() as u64,
                models: vec![],
                message: format!("无法连接本地服务 ({endpoint})：{err}"),
            });
        }
    };

    let latency_ms = started.elapsed().as_millis() as u64;
    if !response.status().is_success() {
        return Ok(LocalConnectionStatus {
            ok: false,
            latency_ms,
            models: vec![],
            message: format!("服务返回错误状态：HTTP {}", response.status()),
        });
    }

    let body_text = response
        .text()
        .await
        .map_err(|e| format!("读取本地模型列表失败：{e}"))?;
    let payload: serde_json::Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("解析本地模型列表失败：{e}"))?;

    let mut models = Vec::new();
    if kind == "ollama" {
        if let Some(arr) = payload.get("models").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                    models.push(name.to_string());
                }
            }
        }
    } else if let Some(arr) = payload.get("data").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                models.push(id.to_string());
            }
        }
    }

    Ok(LocalConnectionStatus {
        ok: true,
        latency_ms,
        models,
        message: format!("连接成功 ({latency_ms} ms)"),
    })
}

/// Spawns a non-blocking connectivity probe and returns a `smol` channel receiver for GPUI.
pub fn spawn_test_connection(
    kind: String,
    base_url: String,
) -> smol::channel::Receiver<Result<LocalConnectionStatus, String>> {
    let (tx, rx) = smol::channel::bounded(1);
    tokio_runtime().spawn(async move {
        let res = test_local_llm_connection(kind, base_url).await;
        let _ = tx.send(res).await;
    });
    rx
}

/// Builds the JSON payload for Ollama `/api/chat` or llama.cpp `/v1/chat/completions`.
pub fn build_local_chat_payload(request: &LocalChatRequest) -> serde_json::Value {
    if request.kind == "ollama" {
        let mut msgs = Vec::new();
        if let Some(sys) = request
            .system_prompt
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            msgs.push(serde_json::json!({ "role": "system", "content": sys }));
        }
        for m in &request.messages {
            let mut obj = serde_json::json!({
                "role": m.role,
                "content": m.content,
            });
            if let Some(img) = &m.image_base64 {
                let raw = img.split_once(',').map(|(_, b)| b).unwrap_or(img.as_str());
                obj["images"] = serde_json::json!([raw]);
            }
            msgs.push(obj);
        }
        serde_json::json!({
            "model": request.model,
            "messages": msgs,
            "stream": true
        })
    } else {
        let mut msgs = Vec::new();
        if let Some(sys) = request
            .system_prompt
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            msgs.push(serde_json::json!({ "role": "system", "content": sys }));
        }
        for m in &request.messages {
            if let Some(img) = &m.image_base64 {
                let data_url = if img.starts_with("data:") {
                    img.clone()
                } else {
                    format!("data:image/png;base64,{img}")
                };
                msgs.push(serde_json::json!({
                    "role": m.role,
                    "content": [
                        { "type": "text", "text": m.content },
                        { "type": "image_url", "image_url": { "url": data_url } }
                    ]
                }));
            } else {
                msgs.push(serde_json::json!({
                    "role": m.role,
                    "content": m.content
                }));
            }
        }
        serde_json::json!({
            "model": request.model,
            "messages": msgs,
            "stream": true
        })
    }
}

/// Streams chat completions from Ollama or llama.cpp over an async `smol` channel consumed by GPUI.
pub fn spawn_local_llm_stream(
    request: LocalChatRequest,
) -> smol::channel::Receiver<LocalStreamChunk> {
    let (tx, rx) = smol::channel::unbounded();
    let base = normalize_base_url(&request.base_url);
    let url = if request.kind == "ollama" {
        format!("{base}/api/chat")
    } else if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    };

    let body = build_local_chat_payload(&request);
    let req_id = request.request_id.clone();

    // Dropping the GPUI receiver must also cancel a pending connect or response read.
    let cancellation = tx.clone();
    let stream = async move {
        let client = match Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.try_send(LocalStreamChunk {
                    request_id: req_id,
                    delta: String::new(),
                    done: true,
                    error: Some(format!("HTTP 客户端构建失败：{e}")),
                    tokens_per_sec: None,
                });
                return;
            }
        };

        let response = match client
            .post(&url)
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.try_send(LocalStreamChunk {
                    request_id: req_id,
                    delta: String::new(),
                    done: true,
                    error: Some(format!("请求本地模型失败 ({url})：{e}")),
                    tokens_per_sec: None,
                });
                return;
            }
        };

        if !response.status().is_success() {
            let status = response.status();
            let detail = response.text().await.unwrap_or_default();
            let _ = tx.try_send(LocalStreamChunk {
                request_id: req_id,
                delta: String::new(),
                done: true,
                error: Some(format!("本地服务返回 {status}: {detail}")),
                tokens_per_sec: None,
            });
            return;
        }

        let started = Instant::now();
        let mut token_count = 0usize;
        let mut buffer = String::new();
        let mut response = response;

        while let Some(chunk_res) = response.chunk().await.transpose() {
            let bytes = match chunk_res {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx.try_send(LocalStreamChunk {
                        request_id: req_id,
                        delta: String::new(),
                        done: true,
                        error: Some(format!("流式读取中断：{e}")),
                        tokens_per_sec: None,
                    });
                    return;
                }
            };

            buffer.push_str(&String::from_utf8_lossy(&bytes));
            while let Some(newline_pos) = buffer.find('\n') {
                let line = buffer[..newline_pos].trim().to_string();
                buffer.drain(..=newline_pos);
                if line.is_empty() {
                    continue;
                }

                if request.kind == "ollama" {
                    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&line) {
                        let delta = json
                            .get("message")
                            .and_then(|m| m.get("content"))
                            .and_then(|c| c.as_str())
                            .unwrap_or("")
                            .to_string();
                        let done = json.get("done").and_then(|d| d.as_bool()).unwrap_or(false);
                        if !delta.is_empty() {
                            token_count += 1;
                        }
                        let elapsed = started.elapsed().as_secs_f64().max(0.05);
                        let tps = if done {
                            Some(token_count as f64 / elapsed)
                        } else {
                            None
                        };
                        let _ = tx.try_send(LocalStreamChunk {
                            request_id: req_id.clone(),
                            delta,
                            done,
                            error: None,
                            tokens_per_sec: tps,
                        });
                        if done {
                            return;
                        }
                    }
                } else if let Some(data) = line.strip_prefix("data: ") {
                    if data == "[DONE]" {
                        let elapsed = started.elapsed().as_secs_f64().max(0.05);
                        let _ = tx.try_send(LocalStreamChunk {
                            request_id: req_id,
                            delta: String::new(),
                            done: true,
                            error: None,
                            tokens_per_sec: Some(token_count as f64 / elapsed),
                        });
                        return;
                    }
                    if let Ok(json) = serde_json::from_str::<serde_json::Value>(data) {
                        let delta = json
                            .get("choices")
                            .and_then(|c| c.get(0))
                            .and_then(|c| c.get("delta"))
                            .and_then(|d| d.get("content"))
                            .and_then(|t| t.as_str())
                            .unwrap_or("")
                            .to_string();
                        if !delta.is_empty() {
                            token_count += 1;
                            let _ = tx.try_send(LocalStreamChunk {
                                request_id: req_id.clone(),
                                delta,
                                done: false,
                                error: None,
                                tokens_per_sec: None,
                            });
                        }
                    }
                }
            }
        }

        let elapsed = started.elapsed().as_secs_f64().max(0.05);
        let _ = tx.try_send(LocalStreamChunk {
            request_id: req_id,
            delta: String::new(),
            done: true,
            error: None,
            tokens_per_sec: Some(token_count as f64 / elapsed),
        });
    };
    tokio_runtime().spawn(async move {
        smol::future::or(cancellation.closed(), stream).await;
    });

    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_reader_closes_a_pending_ollama_stream() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let request = LocalChatRequest {
            request_id: "cancel".into(),
            kind: "ollama".into(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            model: "test".into(),
            messages: vec![],
            system_prompt: None,
        };
        let rx = spawn_local_llm_stream(request);
        let timeout = Duration::from_secs(5);
        listener.set_nonblocking(true).unwrap();
        let start = Instant::now();
        let socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < timeout =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("missing client connection: {e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket.set_read_timeout(Some(timeout)).unwrap();
        let mut reader = BufReader::new(socket);
        let mut length = 0;
        for line in reader.by_ref().lines() {
            let line = line.unwrap().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(value) = line.strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        reader.read_exact(&mut vec![0; length]).unwrap();
        reader
            .get_mut()
            .write_all(
                concat!(
                    "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n",
                    "{\"message\":{\"content\":\"first\"},\"done\":false}\n"
                )
                .as_bytes(),
            )
            .unwrap();
        let first = smol::block_on(smol::future::or(
            async { rx.recv().await.unwrap() },
            async {
                smol::Timer::after(timeout).await;
                panic!("missing first chunk")
            },
        ));
        assert_eq!(first.delta, "first");
        drop(rx);
        match reader.read(&mut [0]) {
            Ok(0) => (),
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => (),
            other => panic!("stream still open: {other:?}"),
        }
    }

    #[test]
    fn normalizes_base_url() {
        assert_eq!(
            normalize_base_url("  http://127.0.0.1:11434/// "),
            "http://127.0.0.1:11434"
        );
    }

    #[test]
    fn builds_multimodal_payload_for_ollama_and_llamacpp() {
        let ollama_req = LocalChatRequest {
            request_id: "r1".into(),
            kind: "ollama".into(),
            base_url: "http://127.0.0.1:11434/".into(),
            model: "qwen2.5-vl:7b".into(),
            messages: vec![LocalChatMessage {
                role: "user".into(),
                content: "Explain this formula".into(),
                image_base64: Some("data:image/png;base64,AAAA".into()),
            }],
            system_prompt: Some("Be concise".into()),
        };
        let payload = build_local_chat_payload(&ollama_req);
        assert_eq!(payload["model"], "qwen2.5-vl:7b");
        assert_eq!(payload["messages"][0]["role"], "system");
        assert_eq!(payload["messages"][1]["images"][0], "AAAA");

        let llama_req = LocalChatRequest {
            kind: "llamacpp".into(),
            ..ollama_req
        };
        let llama_payload = build_local_chat_payload(&llama_req);
        assert_eq!(
            llama_payload["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AAAA"
        );
    }
}

//! A vision-language model on a local server, either Ollama or anything that
//! speaks OpenAI's API, as llama.cpp, LM Studio and vLLM do.

use super::Encoded;
use crate::host::{Cut, Wire};
use crate::value::Json;
use crate::{Error, Result};
use serde_json::json;
use std::time::{Duration, Instant};

const OLLAMA: &str = "http://localhost:11434";
const LLAMA: &str = "http://localhost:8080/v1";

pub struct Server {
    /// Ollama has an API of its own.
    ollama: bool,
    base: String,
    model: String,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Whether a local model server answers, for `monty setup` to report.
pub fn reachable() -> Result<bool> {
    let explicit = var("MONTY_VLM_URL").map(|u| format!("{}/models", u.trim_end_matches('/')));
    Ok(match explicit {
        Some(url) => answers(&url)?,
        None => answers(&format!("{}/api/version", ollama_host()))? || answers(&format!("{LLAMA}/models"))?,
    })
}

fn answers(url: &str) -> Result<bool> {
    match get(url) {
        Ok(_) => Ok(true),
        Err(Fault::Stopped(e)) => Err(e),
        Err(_) => Ok(false),
    }
}

fn ollama_host() -> String {
    let host = var("OLLAMA_HOST").unwrap_or_else(|| OLLAMA.into());
    let host = host.trim_end_matches('/');
    // Ollama itself takes a bare host here, and one without a port.
    let (scheme, rest) = host.split_once("://").unwrap_or(("http", host));
    let port = if rest.rsplit(']').next().unwrap_or_default().contains(':') || scheme == "https" { "" } else { ":11434" };
    format!("{scheme}://{rest}{port}")
}

impl Server {
    /// `MONTY_VLM_URL` wins, then Ollama, then llama.cpp. Ollama is also what a
    /// machine with no server gets, so that its error says what to install.
    pub fn pick() -> Result<Server> {
        if let Some(url) = var("MONTY_VLM_URL") {
            return Server::open(url.trim_end_matches('/'));
        }
        let host = ollama_host();
        if !answers(&format!("{host}/api/version"))? && answers(&format!("{LLAMA}/models"))? {
            return Server::open(LLAMA);
        }
        let model = var("MONTY_VLM").unwrap_or_else(|| "qwen3-vl:4b".into());
        Ok(Server { ollama: true, base: host, model })
    }

    fn open(base: &str) -> Result<Server> {
        let model = match var("MONTY_VLM") {
            Some(m) => m,
            None => {
                let listed = match get(&format!("{base}/models")) {
                    Err(Fault::Stopped(e)) => return Err(e),
                    listed => listed.ok(),
                };
                let first = listed.and_then(|j| j["data"][0]["id"].as_str().map(str::to_string));
                first.ok_or_else(|| {
                    Error::new(format!("cannot list models at {base}"), 0)
                        .hint("set MONTY_VLM to the model name, or start the server")
                })?
            }
        };
        Ok(Server { ollama: false, base: base.into(), model })
    }

    /// Names the weights, for the key an answer is kept under. Two servers may
    /// call different weights by one name.
    pub fn id(&self) -> String {
        let kind = if self.ollama { "ollama" } else { "openai" };
        format!("{kind}/{}/{}", self.base, self.model)
    }

    pub fn chat(&self, prompt: &str, pictures: &[Encoded], schema: Option<&Json>) -> Result<String> {
        let (url, body) = if self.ollama { self.for_ollama(prompt, pictures, schema) } else { self.for_openai(prompt, pictures, schema) };
        let reply = match http("POST", &url, Some(&body), Duration::from_secs(600)) {
            Ok(reply) => reply,
            Err(Fault::Stopped(e)) => return Err(e),
            Err(Fault::Status(404, said)) if self.ollama => {
                return Err(Error::new(format!("ollama refused the request: {}", short(&said)), 0)
                    .hint(format!("ollama pull {}", self.model)));
            }
            Err(Fault::Status(_, said)) => return Err(Error::new(format!("the model server rejected the request: {}", short(&said)), 0)),
            Err(Fault::Lost(why)) if self.ollama => {
                return Err(Error::new(format!("cannot reach ollama at {} ({why})", self.base), 0)
                    .hint(format!("ollama serve, then ollama pull {}", self.model)));
            }
            Err(Fault::Lost(why)) => {
                return Err(Error::new(format!("cannot reach the model server at {} ({why})", self.base), 0)
                    .hint("start llama-server or ollama, or set MONTY_VLM_URL"));
            }
        };
        let said = if self.ollama { &reply["message"]["content"] } else { &reply["choices"][0]["message"]["content"] };
        match said.as_str() {
            Some(text) => Ok(text.trim().to_string()),
            None => Err(Error::new(format!("the model server sent no answer: {}", short(&reply.to_string())), 0)),
        }
    }

    fn for_ollama(&self, prompt: &str, pictures: &[Encoded], schema: Option<&Json>) -> (String, Json) {
        let mut message = json!({"role": "user", "content": prompt});
        if !pictures.is_empty() {
            message["images"] = pictures.iter().map(|p| base64(&p.bytes)).collect();
        }
        let mut body = json!({"model": self.model, "messages": [message], "stream": false});
        if let Some(schema) = schema {
            body["format"] = schema.clone();
        }
        (format!("{}/api/chat", self.base), body)
    }

    fn for_openai(&self, prompt: &str, pictures: &[Encoded], schema: Option<&Json>) -> (String, Json) {
        let mut content = vec![json!({"type": "text", "text": prompt})];
        content.extend(pictures.iter().map(|p| {
            let url = format!("data:{};base64,{}", p.mime, base64(&p.bytes));
            json!({"type": "image_url", "image_url": {"url": url}})
        }));
        let mut body = json!({"model": self.model, "messages": [{"role": "user", "content": content}]});
        if let Some(schema) = schema {
            let wanted = json!({"name": "extract", "schema": schema, "strict": true});
            body["response_format"] = json!({"type": "json_schema", "json_schema": wanted});
        }
        (format!("{}/chat/completions", self.base), body)
    }
}

fn short(text: &str) -> String {
    let said = serde_json::from_str::<Json>(text).ok();
    // Both APIs wrap a refusal, one as text and one as an object.
    let inner = said.as_ref().and_then(|j| j["error"].as_str().or(j["error"]["message"].as_str()));
    inner.unwrap_or(text).trim().chars().take(200).collect()
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let n = part.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - part.len()));
        for i in 0..4 {
            out.push(if i <= part.len() { SIGNS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

// ---- as much of HTTP as one question needs ----------------------------

enum Fault {
    /// No answer came, for a reason a user can read.
    Lost(String),
    /// The server answered with an error of its own.
    Status(u16, String),
    Stopped(Error),
}

fn get(url: &str) -> std::result::Result<Json, Fault> {
    http("GET", url, None, Duration::from_secs(3))
}

fn http(method: &str, url: &str, body: Option<&Json>, wait: Duration) -> std::result::Result<Json, Fault> {
    let until = Instant::now() + wait;
    let cut = |c: Cut| match c {
        Cut::Late => Fault::Lost(format!("no answer after {} seconds", wait.as_secs())),
        Cut::Closed => Fault::Lost("it hung up".into()),
        Cut::Lost(why) => Fault::Lost(why),
        Cut::Stopped(e) => Fault::Stopped(e),
    };
    let bad = || Fault::Lost(format!("{url} is not an http address"));
    let (scheme, rest) = url.split_once("://").ok_or_else(bad)?;
    let secret = match scheme {
        "http" => false,
        "https" => true,
        _ => return Err(bad()),
    };
    let (at, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match at.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, port.parse().map_err(|_| bad())?),
        _ => (at, if secret { 443 } else { 80 }),
    };
    let mut wire = Wire::open(host.trim_matches(['[', ']']), port, secret, until).map_err(cut)?;
    let body = body.map(Json::to_string).unwrap_or_default();
    let head = format!(
        "{method} /{path} HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\nAccept: application/json\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    wire.send_by(head.as_bytes(), until).map_err(cut)?;
    let sent = wire.send_by(body.as_bytes(), until);
    // A server that refuses a long body may answer and hang up before it has
    // read all of it, and the answer says why.
    if let Err(Cut::Stopped(e)) = sent {
        return Err(Fault::Stopped(e));
    }
    let garbled = || Fault::Lost("it does not speak http".into());
    let text = |wire: &mut Wire| Ok(String::from_utf8_lossy(&wire.line_by(until).map_err(cut)?).into_owned());
    let mut status = 100;
    let (mut length, mut chunked) = (None, false);
    while status < 200 {
        let first = text(&mut wire)?;
        let code = first.strip_prefix("HTTP/").and_then(|r| r.split(' ').nth(1)?.parse::<u16>().ok());
        status = code.ok_or_else(garbled)?;
        loop {
            let line = text(&mut wire)?;
            let Some((name, value)) = line.split_once(':') else { break };
            match name.to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse::<usize>().ok(),
                "transfer-encoding" => chunked = value.to_ascii_lowercase().contains("chunked"),
                _ => {}
            }
        }
    }
    let whole = if chunked {
        let mut all = vec![];
        loop {
            let size = text(&mut wire)?;
            let size = size.split(';').next().and_then(|s| usize::from_str_radix(s.trim(), 16).ok()).ok_or_else(garbled)?;
            if size == 0 {
                break all;
            }
            all.extend(wire.take_by(size, until).map_err(cut)?);
            text(&mut wire)?;
        }
    } else if let Some(n) = length {
        wire.take_by(n, until).map_err(cut)?
    } else {
        wire.rest_by(until).map_err(cut)?
    };
    if status >= 300 {
        return Err(Fault::Status(status, String::from_utf8_lossy(&whole).into_owned()));
    }
    serde_json::from_slice(&whole).map_err(|_| Fault::Lost("its answer is not JSON".into()))
}

#[cfg(test)]
mod tests {
    use super::base64;

    /// The examples of RFC 4648, section 10.
    #[test]
    fn base64_reads_as_the_rfc_has_it() {
        for (text, want) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(text.as_bytes()), want);
        }
    }
}

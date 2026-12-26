# The web, written in monty.
#
# HTTP/1.1, server-sent events, websockets, a loopback server and an
# HTML-to-markdown converter, all in the language. The runtime supplies
# only what bottoms out in a syscall or a C library everywhere: TCP and
# TLS through connect(), byte-honest reads on a socket, and entropy
# through sys.random. Every line of protocol, encoding and parsing code
# is monty, so the package reads as an example of the language rather
# than a binding.
#
#     use "web"
#     web.get("https://example.org").status
#     web.markdown("https://example.org/post")

use "sys"

## One HTTP exchange. A non-2xx status is data, not a failure, so
## check ok or status. The headers field is a Json object with
## lowercased names, read it with [header]. The url field is where the
## response came from, after redirects.
type Response = {
  body: str,
  headers: Json,
  ok: bool,
  status: num,
  url: str,
}

## One server-sent event. The event field defaults to "message", data
## joins multi-line data fields with newlines, and id carries the last
## event id when the server sent one.
type Event = {
  data: str,
  event: str,
  id: str?,
}

## One request arriving at [listen]. Answer it with [reply]. The peer
## field is the open conversation.
type Request = {
  body: str,
  headers: Json,
  method: str,
  path: str,
  peer: Socket,
}

# ---- bytes and encodings -------------------------------------------

## The number a string of hex digits names, or -1 when it is not hex.
##
##   _hex_num("1a3f")  #=> 6719
fn _hex_num(text: str) -> num {
  let digits = "0123456789abcdef"
  let source = text.lower().trim()
  if source == "" {
    return -1
  }
  let value = 0
  for c in source {
    let d = -1
    let i = 0
    while i < 16 {
      if digits[i] == c {
        d = i
        break
      }
      i = i + 1
    }
    if d < 0 {
      return -1
    }
    value = value * 16 + d
  }
  return value
}

## The utf-8 bytes of one string, each 0 to 255.
fn _utf8_bytes(text: str) -> num[] {
  let out = []
  for c in text {
    let code = ord(c)
    if code < 128 {
      out.push(code)
    } else if code < 2048 {
      out.push(192 + floor(code / 64))
      out.push(128 + code % 64)
    } else if code < 65536 {
      out.push(224 + floor(code / 4096))
      out.push(128 + floor(code / 64) % 64)
      out.push(128 + code % 64)
    } else {
      out.push(240 + floor(code / 262144))
      out.push(128 + floor(code / 4096) % 64)
      out.push(128 + floor(code / 64) % 64)
      out.push(128 + code % 64)
    }
  }
  return out
}

## How many bytes [text] occupies on the wire. Content-Length counts
## bytes and len() counts characters, which differ beyond ASCII.
##
##   _byte_len("héllo")  #=> 6
fn _byte_len(text: str) -> num {
  let total = 0
  for c in text {
    let code = ord(c)
    if code < 128 {
      total = total + 1
    } else if code < 2048 {
      total = total + 2
    } else if code < 65536 {
      total = total + 3
    } else {
      total = total + 4
    }
  }
  return total
}

fn _hex_byte(b: num) -> str {
  let digits = "0123456789ABCDEF"
  return digits[floor(b / 16)] + digits[b % 16]
}

## Percent-encode [text] for a query value or path segment.
##
##   encode("a b/é")  #=> "a%20b%2F%C3%A9"
fn encode(text: str) -> str {
  let keep = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~"
  let out = []
  for c in text {
    if c in keep {
      out.push(c)
    } else {
      for b in _utf8_bytes(c) {
        out.push("%" + _hex_byte(b))
      }
    }
  }
  return out.join("")
}

## Base64 as RFC 4648 spells it, from bytes to text.
fn _b64(data: num[]) -> str {
  let table = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
  let out = []
  let i = 0
  while i < len(data) {
    let b0 = data[i]
    let b1 = -1
    let b2 = -1
    if i + 1 < len(data) {
      b1 = data[i + 1]
    }
    if i + 2 < len(data) {
      b2 = data[i + 2]
    }
    out.push(table[floor(b0 / 4)])
    if b1 < 0 {
      out.push(table[b0 % 4 * 16])
      out.push("==")
    } else {
      out.push(table[b0 % 4 * 16 + floor(b1 / 16)])
      if b2 < 0 {
        out.push(table[b1 % 16 * 4])
        out.push("=")
      } else {
        out.push(table[b1 % 16 * 4 + floor(b2 / 64)])
        out.push(table[b2 % 64])
      }
    }
    i = i + 3
  }
  return out.join("")
}

## The bytes a hex digest names, two characters to a byte.
fn _hex_bytes(text: str) -> num[] {
  let out = []
  let i = 0
  while i + 1 < len(text) {
    out.push(_hex_num(text[i:i + 2]))
    i = i + 2
  }
  return out
}

## The Sec-WebSocket-Accept value RFC 6455 derives from a key.
fn _accept_key(key: str) -> str {
  return _b64(_hex_bytes(sys.sha1(key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11")))
}

# ---- urls ----------------------------------------------------------

fn _parse_url(url: str) -> {authority: str, host: str, path: str, port: num, tls: bool} {
  if " " in url or "\r" in url or "\n" in url {
    fail("a url cannot hold a space or a line break, so encode it: ${url}")
  }
  let scheme_parts = url.split("://")
  if len(scheme_parts) < 2 {
    fail("no scheme in url: ${url}")
  }
  let scheme = scheme_parts[0].lower()
  if scheme != "http" and scheme != "https" and scheme != "ws" and scheme != "wss" {
    fail("unsupported scheme ${scheme} in ${url}")
  }
  let tls = scheme == "https" or scheme == "wss"
  let rest = scheme_parts[1:].join("://").split("#")[0]
  let slash_parts = rest.split("/")
  let authority = slash_parts[0]
  let path = "/"
  if len(slash_parts) > 1 {
    path = "/" + slash_parts[1:].join("/")
  }
  let host = authority
  let port = 80
  if tls {
    port = 443
  }
  let colon = authority.split(":")
  if len(colon) == 2 {
    host = colon[0]
    let given = colon[1] as? num
    if given == missing {
      fail("bad port in ${url}")
    } else {
      port = given
    }
  }
  return {tls: tls, host: host, port: port, path: path, authority: authority}
}

## [target] resolved against the url a redirect came from.
fn _resolve(base: {authority: str, host: str, path: str, port: num, tls: bool}, target: str) -> str {
  if "://" in target {
    return target
  }
  let scheme = "http"
  if base.tls {
    scheme = "https"
  }
  let origin = "${scheme}://${base.authority}"
  if target.starts_with("/") {
    return origin + target
  }
  let dir = base.path.split("?")[0]
  let pieces = dir.split("/")
  return origin + pieces[:len(pieces) - 1].join("/") + "/" + target
}

fn _origin(u: {authority: str, host: str, path: str, port: num, tls: bool}) -> str {
  return "${u.tls} ${u.host.lower()} ${u.port}"
}

## Whether a header line says who is asking, which only the place it was
## written for may hear.
##
##   _is_secret("Authorization: Bearer x")  #=> true
##   _is_secret("Accept: text/html")  #=> false
fn _is_secret(line: str) -> bool {
  return line.split(":")[0].trim().lower() in ["authorization", "cookie", "proxy-authorization"]
}

## The header lines that may follow a redirect.
fn _carried(extra: str[], from: str, to: str) -> str[] {
  if _origin(_parse_url(from)) == _origin(_parse_url(to)) {
    return extra
  }
  return extra.filter(fn(line: str) => not _is_secret(line))
}

# ---- reading a message head ----------------------------------------

## The number of bytes a content-length names, or missing when it is not a
## plain count.
##
##   _count("12")  #=> 12
##   _count("-5")  #=> missing
##   _count("1e1")  #=> missing
fn _count(value: str) -> num? {
  if value == "" or len(value) > 15 {
    return missing
  }
  for c in value {
    if not c in "0123456789" {
      return missing
    }
  }
  return value as num
}

fn _read_headers(s: Socket) -> {chunked: bool, headers: Json, length: num, location: str, sound: bool} {
  let lines: str[] = []
  while true {
    let line = s.read_line() ?? ""
    if line == "" {
      break
    }
    lines.push(line)
  }
  return _headers_in(lines)
}

fn _headers_in(lines: str[]) -> {chunked: bool, headers: Json, length: num, location: str, sound: bool} {
  let names = []
  let values = []
  let chunked = false
  let length = -1
  let sound = true
  let location = ""
  for line in lines {
    let name = line.split(":")[0]
    let value = ""
    if len(line) > len(name) + 1 {
      value = line[len(name) + 1:].trim()
    }
    let lower = name.lower().trim()
    names.push(lower)
    values.push(json_of(value))
    if lower == "transfer-encoding" and "chunked" in value.lower() {
      chunked = true
    } else if lower == "content-length" {
      let count = _count(value)
      sound = sound and count != missing and (length == -1 or length == count)
      length = count ?? -1
    } else if lower == "location" {
      location = value
    }
  }
  return {headers: json_object(names, values), chunked: chunked, length: length, location: location, sound: sound}
}

fn _read_status(s: Socket, url: str) -> num {
  let line = s.read_line() ?? ""
  if line == "" {
    fail("no response from ${url}")
  }
  let words = line.split(" ")
  if len(words) < 2 {
    fail("bad response from ${url}: ${line}")
  }
  let status = words[1] as? num ?? -1
  if status < 0 {
    fail("bad status from ${url}: ${line}")
  }
  return status
}

fn _read_chunked(s: Socket, url: str) -> str {
  let parts = []
  while true {
    let size_line = s.read_line() ?? ""
    if size_line == "" {
      fail("the chunked body from ${url} ended early")
    }
    let size = _hex_num(size_line.split(";")[0])
    if size < 0 {
      fail("bad chunk size from ${url}: ${size_line}")
    }
    if size == 0 {
      break
    }
    parts.push(s.read(size))
    let after = s.read_line()
  }
  while true {
    let trailer = s.read_line() ?? ""
    if trailer == "" {
      break
    }
  }
  return parts.join("")
}

# ---- requests ------------------------------------------------------

## Extra headers as they go on the wire. A line break inside one would end
## it and start another that the caller never wrote, so it is refused.
fn _header_lines(lines: str[]) -> str {
  let out = ""
  for line in lines {
    let bare = line.trim()
    if "\r" in bare or "\n" in bare {
      fail("a header cannot hold a line break")
    }
    out = out + bare + "\r\n"
  }
  return out
}

fn _fetch(method: str, url: str, body: str, content_type: str, extra: str[], timeout: dur, hops: num) -> Response {
  let u = _parse_url(url)
  let s = connect(u.host, u.port, timeout: timeout, tls: u.tls)
  let head = "${method} ${u.path} HTTP/1.1\r\nHost: ${u.authority}\r\nUser-Agent: monty/0.1\r\nAccept-Encoding: identity\r\nConnection: close\r\n"
  if content_type != "" {
    head = head + _header_lines(["Content-Type: ${content_type}"])
  }
  if body != "" or method == "POST" or method == "PUT" or method == "PATCH" {
    head = head + "Content-Length: ${_byte_len(body)}\r\n"
  }
  s.send(head + _header_lines(extra) + "\r\n" + body)
  let status = _read_status(s, url)
  let meta = _read_headers(s)
  if not meta.sound {
    s.close()
    fail("${url} answered with a content-length that is not one plain count")
  }
  let text = ""
  if method == "HEAD" or status == 204 or status == 304 {
    text = ""
  } else if meta.chunked {
    text = _read_chunked(s, url)
  } else if meta.length >= 0 {
    text = s.read(meta.length)
  } else {
    text = s.read_all()
  }
  s.close()
  let redirect = status == 301 or status == 302 or status == 303 or status == 307 or status == 308
  if redirect and meta.location != "" {
    if hops >= 5 {
      fail("too many redirects at ${url}")
    }
    let target = _resolve(u, meta.location)
    let next_method = method
    let next_body = body
    let next_type = content_type
    if status != 307 and status != 308 and method != "GET" and method != "HEAD" {
      next_method = "GET"
      next_body = ""
      next_type = ""
    }
    return _fetch(next_method, target, next_body, next_type, _carried(extra, url, target), timeout, hops + 1)
  }
  return {status: status, ok: status >= 200 and status < 300, headers: meta.headers, body: text, url: url}
}

## One HTTP exchange with everything explicit. [headers] are extra
## "Name: value" lines, exactly as they go on the wire.
fn request(method: str in ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"], url: str, body: str = "", content_type: str = "", headers: str[] = [], timeout: dur = 10s) -> Response {
  return _fetch(method, url, body, content_type, headers, timeout, 0)
}

## GET [url].
fn get(url: str, headers: str[] = [], timeout: dur = 10s) -> Response {
  return _fetch("GET", url, "", "", headers, timeout, 0)
}

## POST [body] to [url].
fn post(url: str, body: str, content_type: str = "text/plain", headers: str[] = [], timeout: dur = 10s) -> Response {
  return _fetch("POST", url, body, content_type, headers, timeout, 0)
}

## GET [url] and parse the body as JSON. The one call here that treats
## a non-2xx status as a failure, because its contract is the data.
fn json(url: str, headers: str[] = [], timeout: dur = 10s) -> Json {
  let r = _fetch("GET", url, "", "", ["Accept: application/json"] + headers, timeout, 0)
  if not r.ok {
    fail("GET ${url} returned ${r.status}")
  }
  return json_text(r.body)
}

## A response header by [name], case-insensitively, or missing.
fn header(r: Response, name: str) -> str? {
  let found = r.headers.at(name.lower().trim())
  if found == missing {
    return missing
  } else {
    return found as str
  }
}

## GET [url] and hand back the page as markdown, for reading rather
## than rendering. HTML is converted with [to_markdown]; anything
## already plain passes through.
fn markdown(url: str, timeout: dur = 10s) -> str {
  let r = _fetch("GET", url, "", "", ["Accept: text/html, text/plain"], timeout, 0)
  if not r.ok {
    fail("GET ${url} returned ${r.status}")
  }
  let kind = header(r, "content-type") ?? "text/html"
  if "html" in kind.lower() {
    return to_markdown(r.body)
  } else {
    return r.body
  }
}

# ---- server-sent events --------------------------------------------

fn _sse_lines(s: Socket, chunked: bool) -> Stream[str] {
  if chunked {
    let buffer = ""
    while true {
      let size_line = s.read_line() ?? ""
      if size_line == "" {
        break
      }
      let size = _hex_num(size_line.split(";")[0])
      if size <= 0 {
        break
      }
      buffer = buffer + s.read(size)
      let after = s.read_line()
      while "\n" in buffer {
        let pieces = buffer.split("\n")
        let i = 0
        while i < len(pieces) - 1 {
          yield pieces[i].replace("\r", "")
          i = i + 1
        }
        buffer = pieces[len(pieces) - 1]
      }
    }
  } else {
    while true {
      let line = s.read_line()
      if line == missing {
        break
      } else {
        yield line
      }
    }
  }
}

## The events behind [url], lazily. The connection opens on the first
## pull and stays open, so give [timeout] room for quiet spells.
fn events(url: str, headers: str[] = [], timeout: dur = 300s) -> Stream[Event] {
  let u = _parse_url(url)
  let s = connect(u.host, u.port, timeout: timeout, tls: u.tls)
  let head = "GET ${u.path} HTTP/1.1\r\nHost: ${u.authority}\r\nUser-Agent: monty/0.1\r\nAccept: text/event-stream\r\nCache-Control: no-cache\r\nAccept-Encoding: identity\r\nConnection: close\r\n"
  s.send(head + _header_lines(headers) + "\r\n")
  let status = _read_status(s, url)
  if status != 200 {
    fail("events at ${url} returned ${status}")
  }
  let meta = _read_headers(s)
  let event = "message"
  let data = ""
  let id = ""
  for line in _sse_lines(s, meta.chunked) {
    if line == "" {
      if data != "" {
        if id == "" {
          yield {event: event, data: data[:len(data) - 1], id: missing}
        } else {
          yield {event: event, data: data[:len(data) - 1], id: id}
        }
      }
      event = "message"
      data = ""
    } else if line[0:1] != ":" {
      let field = line.split(":")[0]
      let value = ""
      if len(line) > len(field) + 1 {
        value = line[len(field) + 1:]
      }
      if value.starts_with(" ") {
        value = value[1:]
      }
      if field == "data" {
        data = data + value + "\n"
      } else if field == "event" {
        event = value
      } else if field == "id" {
        id = value
      }
    }
  }
}

# ---- websockets ----------------------------------------------------

## Open a websocket at a ws:// or wss:// [url]. The handshake is HTTP
## and the accept key is verified with [_accept_key]. What comes back
## is the plain socket; talk through [ws_send] and [ws_messages].
## [headers] are extra "Name: value" lines on the handshake.
fn ws(url: str, headers: str[] = [], timeout: dur = 10s) -> Socket {
  let u = _parse_url(url)
  let s = connect(u.host, u.port, timeout: timeout, tls: u.tls)
  let key = _b64(sys.random(16))
  s.send("GET ${u.path} HTTP/1.1\r\nHost: ${u.authority}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: ${key}\r\nSec-WebSocket-Version: 13\r\n" + _header_lines(headers) + "\r\n")
  let status = _read_status(s, url)
  let meta = _read_headers(s)
  if status != 101 {
    fail("${url} refused the websocket upgrade with ${status}")
  }
  let accept = meta.headers.at("sec-websocket-accept")
  if accept == missing {
    fail("${url} sent no sec-websocket-accept")
  } else if accept as str != _accept_key(key) {
    fail("${url} answered the websocket handshake with the wrong key")
  }
  return s
}

fn _ws_frame(s: Socket, opcode: num, payload: num[]) -> nil {
  let n = len(payload)
  let mask = sys.random(4)
  let frame = [128 + opcode]
  if n < 126 {
    frame = frame + [128 + n]
  } else if n < 65536 {
    frame = frame + [254, floor(n / 256), n % 256]
  } else {
    frame = frame + [255, 0, 0, 0, 0, floor(n / 16777216) % 256, floor(n / 65536) % 256, floor(n / 256) % 256, n % 256]
  }
  frame = frame + mask
  let i = 0
  while i < n {
    frame.push(payload[i] ^ mask[i % 4])
    i = i + 1
  }
  s.send_raw(frame)
}

## Send one text message on a websocket from [ws].
fn ws_send(s: Socket, text: str) -> nil {
  _ws_frame(s, 1, _utf8_bytes(text))
}

## The text messages arriving on a websocket, lazily. Pings are
## answered, a close frame ends the stream and closes the socket.
fn ws_messages(s: Socket) -> Stream[str] {
  while true {
    let head = s.read_raw(2)
    let opcode = head[0] % 16
    let n = head[1] % 128
    if n == 126 {
      let ext = s.read_raw(2)
      n = ext[0] * 256 + ext[1]
    } else if n == 127 {
      let ext = s.read_raw(8)
      n = ext[4] * 16777216 + ext[5] * 65536 + ext[6] * 256 + ext[7]
    }
    if opcode == 8 {
      s.close()
      break
    } else if opcode == 9 {
      let body = []
      if n > 0 {
        body = s.read_raw(n)
      }
      _ws_frame(s, 10, body)
    } else if opcode == 1 {
      if n > 0 {
        yield s.read(n)
      } else {
        yield ""
      }
    } else if n > 0 {
      let dropped = s.read_raw(n)
    }
  }
}

# ---- a tiny server -------------------------------------------------

native fn _head(peer: Socket) -> str? needs { Net }

native fn _body(peer: Socket, size: num) -> str? needs { Net }

native fn _answer(peer: Socket, text: str) -> nil needs { Net }

## Requests arriving on a loopback [port], one connection each. Answer
## every one with [reply]. A visitor has 10 seconds to send the head of a
## request and 10 more for its body, and one who is slower or hangs up is
## dropped without the loop hearing of it.
##
## It serves one visitor at a time, so a slow one holds up the rest for those
## 20 seconds. It has no keep-alive, TLS, chunked bodies or streamed files,
## and a body over 10 MB is refused. `http.serve` has all of those but TLS, and
## is the server to give to anybody else.
fn listen(port: num) -> Stream[Request] {
  for peer in serve(port) {
    let lines = (_head(peer) ?? "").split("\n").map(fn(l: str) => l.trim()).filter(fn(l: str) => l != "")
    let words = if len(lines) > 0 { lines[0].split(" ") } else { [""] }
    if len(words) < 2 {
      peer.close()
    } else {
      let meta = _headers_in(lines[1:])
      let request = {method: words[0], path: words[1], headers: meta.headers, body: "", peer: peer}
      if not meta.sound or meta.chunked or meta.length > 10_000_000 {
        reply(request, 400)
      } else {
        let body = _body(peer, max(meta.length, 0))
        if body == missing {
          peer.close()
        } else {
          yield {...request, body: body}
        }
      }
    }
  }
}

fn _reason(status: num) -> str {
  if status == 200 {
    return "OK"
  }
  if status == 201 {
    return "Created"
  }
  if status == 204 {
    return "No Content"
  }
  if status == 400 {
    return "Bad Request"
  }
  if status == 404 {
    return "Not Found"
  }
  if status == 500 {
    return "Server Error"
  }
  return "Status"
}

## Answer a request from [listen] and end its connection.
fn reply(r: Request, status: num, body: str = "", content_type: str = "text/plain") -> nil {
  _answer(r.peer, "HTTP/1.1 ${status} ${_reason(status)}\r\n${_header_lines(["Content-Type: ${content_type}"])}Content-Length: ${_byte_len(body)}\r\nConnection: close\r\n\r\n${body}")
}

# ---- html to markdown ----------------------------------------------

let _dropped = "script style noscript template svg head title nav aside footer header form iframe object embed canvas button select option label"

fn _in_words(name: str, words: str) -> bool {
  return " " + name + " " in " " + words + " "
}

## Named and numeric character references, decoded.
fn _entities(text: str) -> str {
  if not "&" in text {
    return text
  }
  let parts = text.split("&")
  let out = [parts[0]]
  let i = 1
  while i < len(parts) {
    let piece = parts[i]
    let semi = piece.split(";")
    let done = false
    if len(semi) > 1 and len(semi[0]) <= 8 {
      let name = semi[0]
      let rest = ""
      if len(piece) > len(name) + 1 {
        rest = piece[len(name) + 1:]
      }
      let ch = ""
      if name == "amp" {
        ch = "&"
      } else if name == "lt" {
        ch = "<"
      } else if name == "gt" {
        ch = ">"
      } else if name == "quot" {
        ch = "\""
      } else if name == "apos" or name == "#39" {
        ch = "'"
      } else if name == "nbsp" {
        ch = " "
      } else if name.starts_with("#") and len(name) > 1 {
        let code = -1
        if (name[1:2] == "x" or name[1:2] == "X") and len(name) > 2 {
          code = _hex_num(name[2:])
        } else {
          code = name[1:] as? num ?? -1
        }
        if code >= 32 and code < 1114112 and not (code >= 55296 and code <= 57343) {
          ch = chr(code)
        }
      }
      if ch != "" {
        out.push(ch)
        out.push(rest)
        done = true
      }
    }
    if not done {
      out.push("&")
      out.push(piece)
    }
    i = i + 1
  }
  return out.join("")
}

fn _text(raw: str, pre: bool) -> str {
  if pre {
    return _entities(raw)
  }
  let t = _entities(raw).replace("\r", " ").replace("\n", " ").replace("\t", " ")
  while "  " in t {
    t = t.replace("  ", " ")
  }
  return t
}

## An attribute value from inside a tag, or "" when absent.
fn _attr(tag: str, name: str) -> str {
  let double = tag.search(" " + name + "=\"[^\"]*\"")
  if double == missing {
    let single = tag.search(" " + name + "='[^']*'")
    if single == missing {
      return ""
    } else {
      return single[len(name) + 3:len(single) - 1]
    }
  } else {
    return double[len(name) + 3:len(double) - 1]
  }
}

## Whether the output so far already ends on a fresh line.
fn _ends_line(parts: str[]) -> bool {
  let i = len(parts) - 1
  while i >= 0 {
    if parts[i] != "" {
      let last = parts[i]
      return last.ends_with("\n")
    }
    i = i - 1
  }
  return true
}

## Cut a page down to the part worth reading: from <body> when there is
## one, then just <article> or <main> when the page marks its content.
fn _main_content(html: str) -> str {
  let doc = html
  let body_split = doc.split("<body")
  if len(body_split) > 1 {
    doc = "<body" + body_split[1:].join("<body")
  }
  for open in ["<article", "<main"] {
    let open_split = doc.split(open)
    if len(open_split) > 1 {
      let inner = open + open_split[1:].join(open)
      doc = inner.split("</" + open[1:] + ">")[0]
      break
    }
  }
  return doc
}

## HTML as markdown, for reading. Boilerplate containers are dropped,
## structure becomes markdown structure, everything else becomes plain
## text. It is a reader, not a browser: scripts never run and layout
## is gone.
fn to_markdown(html: str) -> str {
  let out = []
  let skip = 0
  let pre = 0
  let lists = []
  let counts = []
  let links = []
  let parts = _main_content(html).split("<")
  let index = 0
  for part in parts {
    index = index + 1
    if index == 1 {
      out.push(_text(part, false))
    } else {
      let gt = part.split(">")
      let tag = gt[0]
      let text = ""
      if len(gt) > 1 {
        text = gt[1:].join(">")
      }
      let closing = tag.starts_with("/")
      let inner = tag
      if closing {
        inner = ""
        if len(tag) > 1 {
          inner = tag[1:]
        }
      }
      let name = inner.lower().split(" ")[0].split("\n")[0].split("\t")[0].split("/")[0]
      if name == "" or name.starts_with("!") or name.starts_with("?") {
        let ignored = 0
      } else if _in_words(name, _dropped) {
        if closing {
          if skip > 0 {
            skip = skip - 1
          }
        } else {
          skip = skip + 1
        }
      } else if skip == 0 {
        if name == "h1" or name == "h2" or name == "h3" or name == "h4" or name == "h5" or name == "h6" {
          if closing {
            out.push("\n\n")
          } else {
            let level = name[1:] as? num ?? 1
            out.push("\n\n" + "#".repeat(level) + " ")
          }
        } else if name == "p" or name == "div" or name == "section" or name == "article" or name == "main" or name == "body" or name == "figure" {
          out.push("\n\n")
        } else if name == "br" {
          out.push("\n")
        } else if name == "hr" {
          out.push("\n\n---\n\n")
        } else if name == "b" or name == "strong" {
          if pre == 0 {
            out.push("**")
          }
        } else if name == "i" or name == "em" {
          if pre == 0 {
            out.push("*")
          }
        } else if name == "code" {
          if pre == 0 {
            out.push("`")
          }
        } else if name == "pre" {
          if closing {
            if pre > 0 {
              pre = pre - 1
            }
            if _ends_line(out) {
              out.push("```\n\n")
            } else {
              out.push("\n```\n\n")
            }
          } else {
            pre = pre + 1
            out.push("\n\n```\n")
          }
        } else if name == "ul" or name == "ol" {
          if closing {
            if len(lists) > 0 {
              lists = lists[:len(lists) - 1]
              counts = counts[:len(counts) - 1]
            }
            out.push("\n")
          } else {
            lists.push(name)
            counts.push(0)
          }
        } else if name == "li" {
          if not closing {
            let depth = len(lists)
            let pad = "  ".repeat(max(depth - 1, 0))
            if depth > 0 and lists[depth - 1] == "ol" {
              counts[depth - 1] = counts[depth - 1] + 1
              out.push("\n" + pad + str(counts[depth - 1]) + ". ")
            } else {
              out.push("\n" + pad + "- ")
            }
          }
        } else if name == "blockquote" {
          if closing {
            out.push("\n\n")
          } else {
            out.push("\n\n> ")
          }
        } else if name == "a" {
          if closing {
            let href = ""
            if len(links) > 0 {
              href = links[len(links) - 1]
              links = links[:len(links) - 1]
            }
            if href == "" {
              out = out + ["]"]
            } else {
              out = out + ["](${href})"]
            }
          } else {
            links.push(_attr(tag, "href"))
            out = out + ["["]
          }
        } else if name == "img" {
          if not closing {
            let src = _attr(tag, "src")
            if src != "" {
              out.push("![${_attr(tag, "alt")}](${src})")
            }
          }
        } else if name == "td" or name == "th" {
          if closing {
            out.push(" ")
          } else {
            out.push("| ")
          }
        } else if name == "tr" {
          if closing {
            out.push("|\n")
          }
        } else if name == "table" {
          out.push("\n\n")
        }
      }
      if skip == 0 {
        out.push(_text(text, pre > 0))
      }
    }
  }
  let joined = out.join("")
  while "\n\n\n" in joined {
    joined = joined.replace("\n\n\n", "\n\n")
  }
  return joined.trim()
}

# ---- tests ---------------------------------------------------------

test "hex digits become numbers" {
  assert _hex_num("1a3f") == 6719
  assert _hex_num("FF") == 255
  assert _hex_num("0") == 0
  assert _hex_num("zz") == -1
  assert _hex_num("") == -1
}

test "byte length counts utf-8 bytes" {
  assert _byte_len("hello") == 5
  assert _byte_len("héllo") == 6
  assert _byte_len("🎉") == 4
}

test "percent encoding keeps the unreserved set" {
  assert encode("a b/é") == "a%20b%2F%C3%A9"
  assert encode("safe-1.2_~") == "safe-1.2_~"
}

test "base64 matches RFC 4648" for {input, want} in [
  {input: "", want: ""},
  {input: "f", want: "Zg=="},
  {input: "fo", want: "Zm8="},
  {input: "foo", want: "Zm9v"},
  {input: "foob", want: "Zm9vYg=="},
  {input: "fooba", want: "Zm9vYmE="},
  {input: "foobar", want: "Zm9vYmFy"},
] {
  assert _b64(_utf8_bytes(input)) == want
}

test "the websocket accept key matches RFC 6455" {
  assert _accept_key("dGhlIHNhbXBsZSBub25jZQ==") == "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
}

test "urls split into their parts" {
  let u = _parse_url("https://example.org/a/b?q=1")
  assert u.tls
  assert u.host == "example.org"
  assert u.port == 443
  assert u.path == "/a/b?q=1"
  let plain = _parse_url("http://localhost:8080")
  assert not plain.tls
  assert plain.port == 8080
  assert plain.path == "/"
}

test "redirect targets resolve" {
  let base = _parse_url("https://example.org/a/b")
  assert _resolve(base, "https://other.example/x") == "https://other.example/x"
  assert _resolve(base, "/c") == "https://example.org/c"
  assert _resolve(base, "c") == "https://example.org/a/c"
}

test "a line break cannot get into a request" {
  assert _header_lines([" X-One: 1 "]) == "X-One: 1\r\n"
  assert fails {
    _header_lines(["X-One: 1\r\nX-Two: 2"])
  }
  assert fails {
    _parse_url("http://example.org/a\r\nX-Two: 2")
  }
}

test "entities decode" {
  assert _entities("a &amp; b") == "a & b"
  assert _entities("&lt;p&gt; &#233; &#x41;") == "<p> é A"
  assert _entities("stray & alone") == "stray & alone"
}

test "html becomes markdown" {
  assert to_markdown("<h1>Hi</h1><p>a <b>bold</b> word</p>") == "# Hi\n\na **bold** word"
  assert to_markdown("<p><a href=\"https://x.example\">go</a></p>") == "[go](https://x.example)"
  assert to_markdown("<ul><li>one</li><li>two</li></ul>") == "- one\n- two"
  assert to_markdown("<ol><li>a</li><li>b</li></ol>") == "1. a\n2. b"
  assert to_markdown("<p>x</p><script>alert(1)</script><p>y</p>") == "x\n\ny"
  assert to_markdown("<pre><code>let a = 1\n</code></pre>") == "```\nlet a = 1\n```"
}

test "main content wins over chrome" {
  let page = "<body><nav>menu</nav><article><p>story</p></article><footer>legal</footer></body>"
  assert to_markdown(page) == "story"
}

test "a secret stays with the site it was written for" for {to, kept} in [
  {to: "https://a.example/next", kept: 2},
  {to: "https://A.example:443/", kept: 2},
  {to: "http://a.example/", kept: 1},
  {to: "https://a.example:8443/", kept: 1},
  {to: "https://b.example/", kept: 1},
] {
  assert len(_carried(["Authorization: Bearer x", "Accept: text/html"], "https://a.example/", to)) == kept
}

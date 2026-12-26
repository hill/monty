# The web package

> Design note. Implemented.

> If CPython implements something in Python, monty implements it in monty.
> The runtime supplies only what bottoms out in a syscall or a C library.

`use "web"` gives a program HTTP/1.1, server-sent events, websockets, a
loopback server and an HTML-to-markdown converter. The package is one monty
file, `crates/monty-std/packages/web.mt`, with no native half at all. That is the point of the
note. A language earns trust when its own libraries are written in it, and
a protocol stack is the harshest test a small language can set itself.

## The boundary rule

Python does not implement TLS in Python. Its `ssl` module wraps OpenSSL,
`os.urandom` is a syscall, `socket` wraps the BSD socket calls, and
`hashlib` is C. But `http.client`, `html.parser` and `base64` are ordinary
Python code. Monty draws the same line.

The runtime side, all of it:

1. `connect(host, port, tls: true)` wraps the socket with the platform's
   trust store before handing it over (interp.py `_connect`).
2. Byte-honest reads on a socket. `read_line()` gives one line or
   `missing` at EOF, `read(n)` gives exactly n bytes decoded as utf-8,
   `read_all()` reads to the close, and `read_raw(n)` and `send_raw(bytes)`
   move raw bytes as numbers for framed binary protocols. They share one
   buffer, so a header line and a counted body interleave correctly
   (values.py `Socket`).
3. `ord` and `chr`, so monty can do its own byte arithmetic.
4. `sys.random(n)`, entropy from the operating system. The in-language
   distributions are seeded and repeatable on purpose, so a nonce must
   come from outside them.
5. `json_str`, the inverse of `json_text`, because a program that POSTs
   JSON has to serialise it.

Everything above that line is monty. URL parsing, request formatting,
status and header parsing, content-length and chunked framing, redirects,
percent-encoding, base64, SHA-1, websocket frames and the markdown
converter are all ordinary functions in `web.mt`. A package SHOULD NOT
reach for a native helper when the language can express the job, and this
one proves the language can.

## What a response is

```monty
use "web"
let r = web.get("https://example.org")
r.status                          # 200
r.ok                              # true
web.header(r, "Content-Type")     # "text/html; charset=UTF-8"
r.body
```

A non-2xx status is data, following `sys.sh`, which returns a non-zero
exit code rather than failing. Only a network fault stops the cell, a
refused connection, a timeout, a TLS failure. `web.json` is the one
exception and fails on a non-2xx status, because its contract is the data
and there is nothing honest to return without it.

`web.markdown(url)` is the call written for models. It fetches a page and
hands back markdown from the built-in converter, so one line of monty
replaces a headless browser for reading. The converter is a reader, not a
browser. Scripts never run, layout is gone, and a page that draws itself
with JavaScript comes out thin.

Streams follow docs/streams.md. `web.events(url)` yields server-sent
events lazily and `web.ws_messages(sock)` yields websocket text messages,
so `for` and `take` are the whole consumption story. `web.listen(port)`
yields requests on a loopback port and `web.reply` answers one. The name
is `listen` rather than `serve` because a monty function cannot call a
builtin its own name shadows. It answers one visitor at a time and drops one
who takes more than 10 seconds over either half of a request. Use `http.serve`
for anybody but yourself.

## Rules

1. A request SHOULD carry one timeout that covers connect and each read.
   The default is 10s and quiet SSE streams get 300s.
2. Non-2xx SHOULD be data on the record. Network faults SHOULD fail the
   cell with the url in the message.
3. Response header names are lowercased. `web.header` looks them up
   case-insensitively.
4. One connection per request, `Connection: close` on the wire. The
   request asks for `Accept-Encoding: identity`, so no compressed bodies.
5. Redirects are followed at most five deep. 301, 302 and 303 switch the
   method to GET, 307 and 308 keep it.
6. The converter SHOULD drop chrome (`script`, `style`, `nav`, `footer`
   and their kin) and keep `<article>` or `<main>` when the page marks
   its content.

## Known gaps

No keep-alive and no connection pooling, every request opens a socket.
No gzip, which costs bandwidth against servers that ignore the identity
request. No HTTP/2, whose HPACK compression and binary framing are a
project of their own. Websocket messages are text-only and unfragmented,
and building one costs a monty-side loop per byte, so very large messages
are slow. The SHA-1 handshake check runs through nibble lookup tables
because the language has no bitwise operators, which is fine once per
connection and wrong for bulk hashing. Each of these is a candidate for
the next round, and none changes the API.

## Sources

- [RFC 9110, HTTP Semantics](https://www.rfc-editor.org/rfc/rfc9110)
- [RFC 9112, HTTP/1.1](https://www.rfc-editor.org/rfc/rfc9112)
- [RFC 6455, The WebSocket Protocol](https://www.rfc-editor.org/rfc/rfc6455)
- [WHATWG HTML, server-sent events](https://html.spec.whatwg.org/multipage/server-sent-events.html)
- [RFC 3174, US Secure Hash Algorithm 1](https://www.rfc-editor.org/rfc/rfc3174)
- [RFC 4648, The Base16, Base32, and Base64 Data Encodings](https://www.rfc-editor.org/rfc/rfc4648)
- [httpx documentation](https://www.python-httpx.org/) and
  [Requests](https://requests.readthedocs.io/) for the API shape
- [mozilla/readability](https://github.com/mozilla/readability) and
  [html2text](https://github.com/Alir3z4/html2text) for the converter
- [Jina Reader](https://jina.ai/reader/) for the URL-to-markdown idea

; Doc comments are markdown, so `##   web.get(url)` renders as a code block
; and backticks read as backticks.
((doc_comment) @injection.content
  (#set! injection.language "markdown")
  (#set! injection.include-children))

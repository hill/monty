; Helix capture names. The first matching pattern wins, so the narrow ones
; lead and the bare (identifier) fallback closes the file.

; ---- definitions ----------------------------------------------------

(fn_def name: (identifier) @function)
(native_fn name: (identifier) @function)
(foreign_fn name: (identifier) @function)

(parameter name: (identifier) @variable.parameter)
(foreign_parameter name: (identifier) @variable.parameter)
(type_parameters (type_identifier) @type.parameter)

(let_stmt name: (identifier) @variable)
(let_pair name: (identifier) @variable)
(let_pair issues: (identifier) @variable)

(use_stmt alias: (identifier) @namespace)
(qualified_type namespace: (identifier) @namespace)

; ---- calls ----------------------------------------------------------

(call
  function: (identifier) @function.builtin
  (#any-of? @function.builtin
    "abs" "audio" "bernoulli" "boxplot" "cell" "cell_ptr" "cell_str" "choice"
    "chr" "connect" "density" "ess" "fail" "fields" "files" "floor" "gauss"
    "given" "hist" "image" "is_null" "json" "json_at" "json_names"
    "json_object" "json_of" "json_str" "json_text" "len" "max" "mean" "min"
    "null" "num" "observe" "ord" "p" "print" "prob" "ptr_of" "range"
    "read" "round" "sample" "sd" "seed" "serve" "slider" "stdin" "str" "sum"
    "tail" "uniform" "video" "watch"))

(call function: (identifier) @function)
(method_call method: (identifier) @function.method)

; ---- members --------------------------------------------------------

(attr name: (identifier) @variable.other.member)
(record_entry name: (identifier) @variable.other.member)
(record_type_field name: (identifier) @variable.other.member)
(foreign_field name: (identifier) @variable.other.member)
(pattern_field name: (identifier) @variable.other.member)
(named_argument name: (identifier) @variable.parameter)

; ---- types ----------------------------------------------------------

((type_identifier) @type.builtin
  (#any-of? @type.builtin
    "num" "str" "bool" "dur" "nil" "ptr" "cell"
    "View" "Json" "Socket" "Image" "Region" "Audio" "Transcript" "Video"
    "Clip" "list" "Dist" "Stream"))

(type_identifier) @type

; ---- literals -------------------------------------------------------

(number) @constant.numeric
(duration) @constant.numeric
(boolean) @constant.builtin.boolean
(missing) @constant.builtin
(hole) @constant.builtin

(escape_sequence) @constant.character.escape
(string) @string
(fstring) @string
(interpolation ["{" "}"] @punctuation.special)

(comment) @comment.line
(doc_comment) @comment.block.documentation

; ---- keywords -------------------------------------------------------

["if" "else" "match"] @keyword.control.conditional
["for" "while" "break"] @keyword.control.repeat
["return" "yield"] @keyword.control.return
"use" @keyword.control.import
["and" "or" "not" "in" "as" "to" "where" "near" "within"] @keyword.operator
["fn" "type"] @keyword.function
["native" "foreign"] @keyword.storage.modifier
["let" "test" "assert"] @keyword
(hook_keyword) @keyword
(fails_keyword) @keyword
(foreign_keyword) @keyword

; ---- operators ------------------------------------------------------

; Sift, conditioning, the pipe, similarity and coalesce carry monty's
; meaning, so they take the keyword colour rather than the arithmetic one.
["@" "|" "|>" "~" "??"] @keyword.operator

["=" "->" "=>" "+" "-" "*" "/" "%" "==" "!=" "<" "<=" ">" ">=" "&" "?"] @operator

"..." @punctuation.special
["," ":" "."] @punctuation.delimiter
["(" ")" "[" "]" "{" "}" "[]"] @punctuation.bracket

; ---- fallback -------------------------------------------------------

(identifier) @variable

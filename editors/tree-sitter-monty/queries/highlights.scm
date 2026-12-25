; Helix capture names. The first matching pattern wins, so the narrow ones
; lead and the bare (identifier) fallback closes the file.

; ---- definitions ----------------------------------------------------

(fn_def name: (identifier) @function)
(native_fn name: (identifier) @function)
(foreign_fn name: (identifier) @function)
(service_op name: (identifier) @function)

(parameter name: (identifier) @variable.parameter)
(foreign_parameter name: (identifier) @variable.parameter)
(type_parameter name: (type_identifier) @type.parameter)
(type_parameter bound: (type_identifier) @keyword.storage.modifier)

(let_stmt name: (identifier) @variable)
(let_pair name: (identifier) @variable)
(let_pair issues: (identifier) @variable)

(use_stmt alias: (identifier) @namespace)
(qualified_type namespace: (identifier) @namespace)

; ---- attributes -----------------------------------------------------

(attribute ["@" "."] @attribute)
(attribute name: (identifier) @attribute)
; `@derive(Row, Csv)` names what to write, and none of those is a variable.
(attribute arguments: (argument_list (identifier) @type))

; ---- calls ----------------------------------------------------------

; The three regions below come from scripts/build_editor_words.py. Edit that,
; not these patterns.
; >>> generated: builtins
(call
  function: (identifier) @function.builtin
  (#any-of? @function.builtin
    "Map" "Set" "abs" "audio" "bernoulli" "boxplot" "cell" "cell_ptr"
    "cell_str" "choice" "chr" "colour" "connect" "density" "ess" "fail"
    "fields" "files" "floor" "gauss" "given" "hist" "image" "is_null" "json"
    "json_object" "json_of" "json_text" "len" "max" "mean" "min" "null"
    "num" "observe" "ord" "p" "paint" "print" "prob" "ptr_of" "range" "read"
    "rgb" "round" "sample" "sd" "seed" "serve" "slider" "stdin" "str" "tail"
    "uniform" "video" "watch"))
; <<< generated

; Core constructors the generated list does not carry.
(call
  function: (identifier) @function.builtin
  (#any-of? @function.builtin "Column" "Table"))

(call function: (identifier) @function)

; >>> generated: methods
(method_call
  method: (identifier) @function.builtin
  (#any-of? @function.builtin
    "add" "all" "any" "ask" "at" "chars" "chunk" "close" "collect" "compact"
    "contains" "count" "count_matches" "describe" "drop" "drop_while"
    "ends_with" "enumerate" "filter" "find" "find_all" "first" "flat_map"
    "flatten" "frames" "get" "has" "index_of" "items" "join" "keys" "kind"
    "last" "lines" "lower" "map" "matches" "max" "max_by" "min" "min_by"
    "names" "pad_end" "pad_start" "pairs" "pixels" "push" "read" "read_all"
    "read_line" "read_raw" "reduce" "remove" "repeat" "replace" "reverse"
    "search" "send" "send_raw" "sort" "split" "starts_with" "stride" "sum"
    "sum_by" "take" "take_while" "tally" "text" "title" "trim" "trim_end"
    "trim_start" "unique" "upper" "values" "windows" "words"))
; <<< generated

(method_call method: (identifier) @function.method)

; ---- members --------------------------------------------------------

(attr name: (identifier) @variable.other.member)
(record_entry name: (identifier) @variable.other.member)
(record_type_field name: (identifier) @variable.other.member)
(foreign_field name: (identifier) @variable.other.member)
(pattern_field name: (identifier) @variable.other.member)
(named_argument name: (identifier) @variable.parameter)

; ---- types ----------------------------------------------------------

; >>> generated: types
((type_identifier) @type.builtin
  (#any-of? @type.builtin
    "Audio" "Clip" "Colour" "Dist" "Image" "Json" "Region" "Set" "Socket"
    "Stream" "Transcript" "Video" "View" "bool" "cell" "cstr" "dur" "f64"
    "i32" "i64" "list" "nil" "num" "ptr" "str"))
; <<< generated

; Core types the generated list does not carry.
((type_identifier) @type.builtin
  (#any-of? @type.builtin "Column" "Map" "Seq" "Table"))

(type_identifier) @type
(unit (identifier) @type)

; ---- literals -------------------------------------------------------

(number) @constant.numeric
(duration) @constant.numeric
(boolean) @constant.builtin.boolean
(missing) @constant.builtin
(hole) @constant.builtin

(escape_sequence) @constant.character.escape
(string) @string
(interpolation ["${" "}"] @punctuation.special)

(comment) @comment.line
(doc_comment) @comment.block.documentation

; ---- keywords -------------------------------------------------------

["if" "else" "match"] @keyword.control.conditional
["for" "while" "break" "continue"] @keyword.control.repeat
["return" "yield"] @keyword.control.return
"use" @keyword.control.import
["and" "or" "not" "in" "as" "to" "where" "near" "within"] @keyword.operator
["fn" "type" "service" "layer"] @keyword.function
["native" "foreign"] @keyword.storage.modifier
["let" "test" "assert" "provide" "needs" "default"] @keyword
(hook_keyword) @keyword
(fails_keyword) @keyword
(foreign_keyword) @keyword

; ---- operators ------------------------------------------------------

; Sift, conditioning, the pipe, similarity and coalesce carry monty's
; meaning, so they take the keyword colour rather than the arithmetic one.
["@" "|" "|>" "~" "??"] @keyword.operator

["=" "->" "=>" "+" "-" "*" "**" "/" "%" "==" "!=" "<" "<=" ">" ">="
 "&" "^" "<<" ">>" "?"] @operator

"..." @punctuation.special
["," ":" "." "?."] @punctuation.delimiter
["(" ")" "[" "]" "{" "}" "[]"] @punctuation.bracket

; ---- fallback -------------------------------------------------------

(identifier) @variable

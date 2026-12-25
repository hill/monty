" Vim syntax file
" Language: monty

if exists("b:current_syntax")
  finish
endif

syn iskeyword @,48-57,_

" Strings come first so a # inside one stays a string.
syn match montyEscape "\\\%([$ntr0\"\\]\|u\x\{4}\|x\x\{2}\)" contained
syn region montyInterp matchgroup=montyInterpBrace start="\${" end="}" contained
      \ contains=montyString,montyNumber,montyKeyword,montyBuiltin,montyOperator
syn region montyString start=+"+ skip=+\\.+ end=+"+ contains=montyEscape,montyInterp

" A later match outranks an earlier one at the same position, so the doc form
" has to come second to win the ## it shares with the plain form.
syn match montyComment "#.*$" contains=@Spell
syn match montyDocComment "^\s*##.*$" contains=@Spell

syn match montyDuration "\<\%(\d\+\%(\.\d\+\)\?\|\.\d\+\)s\>"
syn match montyNumber "\<\d\+\%(\.\d\+\)\?\>"
syn match montyNumber "\.\d\+\>"

" The three regions below come from scripts/build_editor_words.py. Edit that,
" not these lines.
" >>> generated: keywords
syn keyword montyConditional if else match
syn keyword montyRepeat for while break continue
syn keyword montyStatement return yield
syn keyword montyKeyword let test assert
syn keyword montyStorage fn type use native foreign struct
syn keyword montyOperator and or not in as fails near to where within
syn keyword montyBoolean true false
syn keyword montyConstant missing
" <<< generated

" before and after open a block; anywhere else they are ordinary names.
syn match montyHook "^\s*\%(before\|after\)\ze\s*{"

" >>> generated: types
syn keyword montyType Audio Clip Colour Column Dist Image Json Region Set Socket Stream
syn keyword montyType Table Transcript Video View bool cell cstr dur f64 i32 i64 list
syn keyword montyType nil num ptr str
" <<< generated

syn match montyUserType "\<\u\w*\>"

" >>> generated: builtins
syn keyword montyBuiltin Column Map Set Table abs audio bernoulli boxplot cell cell_ptr
syn keyword montyBuiltin cell_str choice chr colour connect density ess fail fields
syn keyword montyBuiltin files floor gauss given hist image is_null json json_object
syn keyword montyBuiltin json_of json_text len max mean min null num observe ord p paint
syn keyword montyBuiltin print prob ptr_of range read rgb round sample sd seed serve
syn keyword montyBuiltin slider stdin str tail uniform video watch
" <<< generated

syn match montyFunction "\<fn\s\+\zs\w\+"
syn match montyFunction "\<\h\w*\ze\s*("
syn match montyMember "\.\zs\h\w*"

syn match montyOperator "[+\-*/%=<>&^?]\|==\|!=\|<=\|>=\|<<\|>>"
" The operators monty adds, plus the two arrows. Defined last so the arrows
" beat the bare minus and equals above, and |> beats the bare bar.
syn match montyEvidence "|>\|??\|[~@|]\|->\|=>"
syn match montyDelimiter "\.\.\."

hi def link montyComment Comment
hi def link montyDocComment SpecialComment
hi def link montyString String
hi def link montyEscape SpecialChar
hi def link montyInterpBrace Special
hi def link montyNumber Number
hi def link montyDuration Number
hi def link montyBoolean Boolean
hi def link montyConstant Constant
hi def link montyConditional Conditional
hi def link montyRepeat Repeat
hi def link montyStatement Statement
hi def link montyKeyword Keyword
hi def link montyStorage StorageClass
hi def link montyHook Keyword
hi def link montyOperator Operator
hi def link montyEvidence Special
hi def link montyDelimiter Special
hi def link montyType Type
hi def link montyUserType Type
hi def link montyBuiltin Function
hi def link montyFunction Function
hi def link montyMember Identifier

let b:current_syntax = "monty"

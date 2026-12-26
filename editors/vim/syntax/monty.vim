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
" Three quotes at each end, with nothing special between. Coming second, it wins
" the first quote from the plain form.
syn region montyString start=+"""+ end=+"""\ze\%([^"]\|$\)+

" A later match outranks an earlier one at the same position, so the doc form
" has to come second to win the ## it shares with the plain form.
syn match montyComment "#.*$" contains=@Spell
syn match montyDocComment "^\s*##.*$" contains=@Spell

" An underscore separates digits, and only a number that is not a duration
" takes an exponent.
syn match montyNumber "\<\d\%(_\?\d\)*\%(\.\d\%(_\?\d\)*\)\?\%([eE][+-]\?\d\+\)\?\>"
syn match montyNumber "\.\d\%(_\?\d\)*\%([eE][+-]\?\d\+\)\?\>"
syn match montyDuration "\<\%(\d\%(_\?\d\)*\%(\.\d\%(_\?\d\)*\)\?\|\.\d\%(_\?\d\)*\)s\>"

" The three regions below come from `just editor-words`. Edit its lists,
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
syn keyword montyType Audio Clip Colour Column Dist Image Json Map Region Seq Set Socket
syn keyword montyType Stream Table Transcript Video View bool cell cstr dur f64 i32 i64
syn keyword montyType list nil num ptr str
" <<< generated

syn match montyUserType "\<\u\w*\>"

" >>> generated: builtins
syn keyword montyBuiltin Column Map Set Table abs audio bernoulli beside boxplot cell
syn keyword montyBuiltin cell_ptr cell_str choice chr colour connect density ess fail
syn keyword montyBuiltin fields files floor gauss given hist image is_null json
syn keyword montyBuiltin json_object json_of json_text len max mean min null num observe
syn keyword montyBuiltin ord p paint print prob ptr_of range read rgb round sample sd
syn keyword montyBuiltin seed serve slider stdin str tail uniform video watch
" <<< generated

syn match montyFunction "\<fn\s\+\zs\w\+"
syn match montyFunction "\<\h\w*\ze\s*("
" The second look behind keeps the name after a spread out of it.
syn match montyMember "\%(\%(^\|[^.]\)\.\)\@2<=\h\w*"

syn match montyOperator "[+\-*/%=<>&^?]\|==\|!=\|<=\|>=\|<<\|>>"
" The operators monty adds, plus the two arrows. Defined last so the arrows
" beat the bare minus and equals above, and |> beats the bare bar.
syn match montyEvidence "|>\|??\|?\.\|\*\*\|[~@|]\|->\|=>"
syn match montyDelimiter "\.\.\."

" These words are ordinary names anywhere else, so each takes its colour from
" what stands beside it. They come last to outrank the function and the
" operator patterns.
syn match montyStorage "^\s*\zs\%(service\|layer\)\ze\s\+\h"
syn match montyKeyword "\<provide\ze\s\+\%(\%(and\|as\|assert\|break\|continue\|else\|false\|fn\|for\|foreign\|if\|in\|let\|match\|missing\|native\|not\|or\|return\|test\|true\|type\|use\|while\|yield\)\>\)\@!\h"
syn match montyKeyword "\<needs\ze\s*{"
syn match montyKeyword "\<default\ze\s\+\h[[:alnum:]_.]*\s*{"
syn match montyBound "\<\h\w*\s*:\s*\%(ord\|lit\|nums\)\ze\s*[],]" contains=montyUserType,montyBoundWord
syn keyword montyBoundWord ord lit nums contained

" An @ that opens its line is an attribute, and any other is a confidence.
syn match montyAttribute "^\s*\zs@\h[[:alnum:]_.]*"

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
hi def link montyBoundWord StorageClass
hi def link montyAttribute PreProc
hi def link montyOperator Operator
hi def link montyEvidence Special
hi def link montyDelimiter Special
hi def link montyType Type
hi def link montyUserType Type
hi def link montyBuiltin Function
hi def link montyFunction Function
hi def link montyMember Identifier

let b:current_syntax = "monty"

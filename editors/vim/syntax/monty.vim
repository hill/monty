" Vim syntax file
" Language: monty

if exists("b:current_syntax")
  finish
endif

syn iskeyword @,48-57,_

" Strings come first so a # inside one stays a string.
syn match montyEscape "\\\%([ntr0\"\\]\|u\x\{4}\|x\x\{2}\)" contained
syn region montyString start=+"+ skip=+\\.+ end=+"+ contains=montyEscape
syn match montyFEscape "\\.\|{{\|}}" contained
syn region montyInterp matchgroup=montyInterpBrace start="{" end="}" contained
      \ contains=montyString,montyNumber,montyKeyword,montyBuiltin,montyOperator
syn region montyFString start=+f"+ skip=+\\.+ end=+"+ contains=montyFEscape,montyInterp

" A later match outranks an earlier one at the same position, so the doc form
" has to come second to win the ## it shares with the plain form.
syn match montyComment "#.*$" contains=@Spell
syn match montyDocComment "^\s*##.*$" contains=@Spell

syn match montyDuration "\<\%(\d\+\%(\.\d\+\)\?\|\.\d\+\)s\>"
syn match montyNumber "\<\d\+\%(\.\d\+\)\?\>"
syn match montyNumber "\.\d\+\>"

syn keyword montyConditional if else match
syn keyword montyRepeat for while break
syn keyword montyStatement return yield assert
syn keyword montyKeyword let test
syn keyword montyStorage fn type use native foreign
syn keyword montyOperator and or not in as where to fails
syn keyword montyBoolean true false
syn keyword montyConstant missing

" before and after open a block; anywhere else they are ordinary names.
syn match montyHook "^\s*\%(before\|after\)\ze\s*{"

syn keyword montyType num str bool dur nil ptr cell i32 i64 f64 cstr
syn keyword montyType View Json Socket Image Region Audio Transcript Video Clip
syn keyword montyType list Dist Stream

syn match montyUserType "\<\u\w*\>"

syn keyword montyBuiltin abs audio bernoulli boxplot cell cell_ptr cell_str
syn keyword montyBuiltin choice chr connect density ess fail fields files floor
syn keyword montyBuiltin gauss given hist image is_null json json_at json_names
syn keyword montyBuiltin json_object json_of json_str json_text len max mean min
syn keyword montyBuiltin near null observe ord p print prob ptr_of range read
syn keyword montyBuiltin round sample sd seed serve slider stdin sum tail
syn keyword montyBuiltin uniform video watch

syn match montyFunction "\<fn\s\+\zs\w\+"
syn match montyFunction "\<\h\w*\ze\s*("
syn match montyMember "\.\zs\h\w*"

syn match montyOperator "[+\-*/%=<>&?]\|==\|!=\|<=\|>="
" The operators monty adds, plus the two arrows. Defined last so the arrows
" beat the bare minus and equals above.
syn match montyEvidence "??\|[~@|]\|->\|=>"
syn match montyDelimiter "\.\.\."

hi def link montyComment Comment
hi def link montyDocComment SpecialComment
hi def link montyString String
hi def link montyFString String
hi def link montyEscape SpecialChar
hi def link montyFEscape SpecialChar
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

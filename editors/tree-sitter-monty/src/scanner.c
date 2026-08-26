#include "tree_sitter/parser.h"

enum TokenType {
  NO_NEWLINE,
  STRING_CONTENT,
  FSTRING_CONTENT,
  ERROR_SENTINEL,
};

void *tree_sitter_monty_external_scanner_create(void) { return NULL; }

void tree_sitter_monty_external_scanner_destroy(void *payload) {}

unsigned tree_sitter_monty_external_scanner_serialize(void *payload, char *buffer) {
  return 0;
}

void tree_sitter_monty_external_scanner_deserialize(void *payload, const char *buffer,
                                                    unsigned length) {}

// A call or index extends the expression to its left only when it opens on
// the same line, so `xs.map(f)` on one line is a call and a `(` or `[` that
// starts a line begins a new statement. Nothing in the token stream records
// that, so the gap between the previous token and this one gets walked here.
// The token carries no text: it only says the gap held no newline.
bool tree_sitter_monty_external_scanner_scan(void *payload, TSLexer *lexer,
                                             const bool *valid_symbols) {
  if (valid_symbols[ERROR_SENTINEL]) return false;

  // The run between the quotes is scanned here rather than by a rule, because
  // a rule would let the extras in and a `#` in a string would open a comment.
  if (valid_symbols[STRING_CONTENT] || valid_symbols[FSTRING_CONTENT]) {
    bool fstring = valid_symbols[FSTRING_CONTENT];
    bool any = false;
    // A string runs to its closing quote whatever lies between, newlines
    // included.
    while (!lexer->eof(lexer)) {
      int32_t c = lexer->lookahead;
      if (c == '"' || c == '\\') break;
      if (fstring && (c == '{' || c == '}')) break;
      lexer->advance(lexer, false);
      any = true;
    }
    if (!any) return false;
    lexer->result_symbol = fstring ? FSTRING_CONTENT : STRING_CONTENT;
    lexer->mark_end(lexer);
    return true;
  }

  if (!valid_symbols[NO_NEWLINE]) return false;

  while (!lexer->eof(lexer)) {
    if (lexer->lookahead == '\n') return false;
    if (lexer->lookahead == ' ' || lexer->lookahead == '\t' || lexer->lookahead == '\r') {
      lexer->advance(lexer, true);
    } else if (lexer->lookahead == '#') {
      // A comment runs to the end of its line, so reaching one means the
      // newline that closes it is still ahead.
      return false;
    } else {
      break;
    }
  }

  // Succeeding here hands the parser this token in place of whatever the
  // internal lexer would have produced, so it has to stay quiet unless a
  // call or an index really does follow.
  if (lexer->lookahead != '(' && lexer->lookahead != '[') return false;

  // The token is zero width. Marking the end now frees the rest of the
  // function to read ahead without lengthening it.
  lexer->mark_end(lexer);

  if (lexer->lookahead == '[') {
    lexer->advance(lexer, false);
    // `[]` is the list-type suffix, never an index, and emitting here would
    // pin the parser to the index reading before it sees the `]`.
    if (lexer->lookahead == ']') return false;
  }

  lexer->result_symbol = NO_NEWLINE;
  return true;
}

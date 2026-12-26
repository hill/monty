#include "tree_sitter/parser.h"

#include <string.h>

// The order is that of `externals` in grammar.js.
enum TokenType {
  SAME_LINE_PAREN,
  SAME_LINE_BRACKET,
  TYPE_BRACKET,
  INFIX_AT,
  INFIX_TO,
  INFIX_NEAR,
  INFIX_WITHIN,
  INFIX_WHERE,
  SERVICE,
  LAYER,
  PROVIDE,
  NEEDS,
  BEFORE,
  AFTER,
  FAILS,
  DOC_COMMENT,
  STRING_CONTENT,
  RAW_STRING,
  ERROR_SENTINEL,
};

// What has to surround a word before it is more than a name.
enum Position {
  // On the line of the expression it extends.
  INFIX,
  // A name follows on the same line, and is not a word that extends the
  // expression or the signature before it.
  HEAD,
  // A brace follows.
  BRACE,
  // A brace follows on the same line.
  BLOCK,
};

typedef struct {
  const char *text;
  enum TokenType token;
  enum Position position;
} SoftWord;

static const SoftWord SOFT_WORDS[] = {
    {"to", INFIX_TO, INFIX},        {"near", INFIX_NEAR, INFIX},
    {"within", INFIX_WITHIN, INFIX}, {"where", INFIX_WHERE, INFIX},
    {"service", SERVICE, HEAD},     {"layer", LAYER, HEAD},
    {"provide", PROVIDE, HEAD},     {"needs", NEEDS, BRACE},
    {"before", BEFORE, BLOCK},      {"after", AFTER, BLOCK},
    {"fails", FAILS, BLOCK},
};

static const char *const KEYWORDS[] = {
    "let",    "fn",     "if",      "else", "for",   "while", "in",     "return", "break",
    "continue", "true", "false",   "missing", "and", "or",   "not",    "type",   "as",
    "yield",  "test",   "assert",  "use",  "native", "foreign", "match",
};

#define COUNT(array) (sizeof(array) / sizeof((array)[0]))

// Longer than every word above, so a word cut short to fit equals none of them.
#define WORD_SIZE 12

void *tree_sitter_monty_external_scanner_create(void) { return NULL; }

void tree_sitter_monty_external_scanner_destroy(void *payload) {}

unsigned tree_sitter_monty_external_scanner_serialize(void *payload, char *buffer) {
  return 0;
}

void tree_sitter_monty_external_scanner_deserialize(void *payload, const char *buffer,
                                                    unsigned length) {}

static bool is_blank(int32_t c) { return c == ' ' || c == '\t' || c == '\r'; }

// Monty has no operator outside ASCII, so any character beyond it is a letter.
static bool is_word_start(int32_t c) {
  return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_' || c > 127;
}

static bool is_word(int32_t c) { return is_word_start(c) || (c >= '0' && c <= '9'); }

static void read_word(TSLexer *lexer, char *word) {
  unsigned length = 0;
  while (is_word(lexer->lookahead)) {
    if (length < WORD_SIZE - 1) {
      word[length++] = lexer->lookahead > 127 ? '?' : (char)lexer->lookahead;
    }
    lexer->advance(lexer, false);
  }
  word[length] = '\0';
}

static bool is_keyword(const char *word) {
  for (unsigned i = 0; i < COUNT(KEYWORDS); i++) {
    if (strcmp(word, KEYWORDS[i]) == 0) return true;
  }
  return false;
}

static bool extends(const char *word) {
  for (unsigned i = 0; i < COUNT(SOFT_WORDS); i++) {
    if ((SOFT_WORDS[i].position == INFIX || SOFT_WORDS[i].token == NEEDS) &&
        strcmp(word, SOFT_WORDS[i].text) == 0) return true;
  }
  return false;
}

static bool name_follows(TSLexer *lexer) {
  while (is_blank(lexer->lookahead)) lexer->advance(lexer, false);
  if (!is_word_start(lexer->lookahead)) return false;
  char word[WORD_SIZE];
  read_word(lexer, word);
  return !is_keyword(word) && !extends(word);
}

static bool brace_follows(TSLexer *lexer) {
  while (!lexer->eof(lexer)) {
    if (is_blank(lexer->lookahead) || lexer->lookahead == '\n') {
      lexer->advance(lexer, false);
    } else if (lexer->lookahead == '#') {
      while (!lexer->eof(lexer) && lexer->lookahead != '\n') lexer->advance(lexer, false);
    } else {
      break;
    }
  }
  return lexer->lookahead == '{';
}

static bool block_follows(TSLexer *lexer) {
  while (is_blank(lexer->lookahead)) lexer->advance(lexer, false);
  return lexer->lookahead == '{';
}

static bool scan_soft_word(TSLexer *lexer, const bool *valid_symbols, bool same_line) {
  bool wanted = false;
  for (unsigned i = 0; i < COUNT(SOFT_WORDS); i++) {
    wanted = wanted || valid_symbols[SOFT_WORDS[i].token];
  }
  if (!wanted) return false;

  char word[WORD_SIZE];
  read_word(lexer, word);
  lexer->mark_end(lexer);
  for (unsigned i = 0; i < COUNT(SOFT_WORDS); i++) {
    const SoftWord *soft = &SOFT_WORDS[i];
    if (!valid_symbols[soft->token] || strcmp(word, soft->text) != 0) continue;
    lexer->result_symbol = soft->token;
    switch (soft->position) {
      case INFIX: return same_line;
      case HEAD: return name_follows(lexer);
      case BRACE: return brace_follows(lexer);
      case BLOCK: return block_follows(lexer);
    }
  }
  return false;
}

// The run between the quotes is scanned here rather than by a rule, because a
// rule would let the extras in and a `#` in a string would open a comment.
static bool scan_string_content(TSLexer *lexer) {
  bool any = false;
  lexer->result_symbol = STRING_CONTENT;
  // A string runs to its closing quote whatever lies between, newlines
  // included.
  while (!lexer->eof(lexer)) {
    int32_t c = lexer->lookahead;
    if (c == '"' || c == '\\') break;
    if (c == '$') {
      // Only `${` opens an interpolation. The end is marked before the
      // dollar so that a dollar standing alone stays inside the run, and the
      // mark below moves it back out again.
      lexer->mark_end(lexer);
      lexer->advance(lexer, false);
      if (lexer->lookahead == '{') return any;
      any = true;
      continue;
    }
    lexer->advance(lexer, false);
    any = true;
  }
  if (!any) return false;
  lexer->mark_end(lexer);
  return true;
}

// Three quotes at each end, and nothing between them has a meaning. A run of
// three or more closes it, and a rule grammar would stop at the third.
static bool scan_raw_string(TSLexer *lexer) {
  for (unsigned i = 0; i < 3; i++) {
    if (lexer->lookahead != '"') return false;
    lexer->advance(lexer, false);
  }
  while (!lexer->eof(lexer)) {
    unsigned run = 0;
    while (lexer->lookahead == '"') {
      lexer->advance(lexer, false);
      run++;
    }
    if (run >= 3) {
      lexer->mark_end(lexer);
      lexer->result_symbol = RAW_STRING;
      return true;
    }
    if (run == 0) lexer->advance(lexer, false);
  }
  return false;
}

// A bracket with nothing in it is the list-type suffix, which the rule grammar
// reads as one token.
static bool scan_bracket(TSLexer *lexer, const bool *valid_symbols, bool same_line) {
  if (valid_symbols[TYPE_BRACKET]) {
    // A type takes its bracket from a later line too, as the parser does.
    lexer->advance(lexer, false);
    lexer->mark_end(lexer);
    lexer->result_symbol = TYPE_BRACKET;
  } else if (valid_symbols[SAME_LINE_BRACKET] && same_line) {
    lexer->mark_end(lexer);
    lexer->advance(lexer, false);
    lexer->result_symbol = SAME_LINE_BRACKET;
  } else {
    return false;
  }
  while (is_blank(lexer->lookahead) || lexer->lookahead == '\n') lexer->advance(lexer, false);
  return lexer->lookahead != ']';
}

bool tree_sitter_monty_external_scanner_scan(void *payload, TSLexer *lexer,
                                             const bool *valid_symbols) {
  if (valid_symbols[ERROR_SENTINEL]) return false;
  if (valid_symbols[STRING_CONTENT]) return scan_string_content(lexer);

  // Whether a token continues the line before it is lost once whitespace is
  // dropped, so the gap gets walked here.
  bool same_line = true;
  uint32_t indent = 0;
  while (is_blank(lexer->lookahead) || lexer->lookahead == '\n') {
    indent++;
    if (lexer->lookahead == '\n') {
      same_line = false;
      indent = 0;
    }
    lexer->advance(lexer, true);
  }

  switch (lexer->lookahead) {
    case '#':
      if (!valid_symbols[DOC_COMMENT] || lexer->get_column(lexer) != indent) return false;
      lexer->advance(lexer, false);
      if (lexer->lookahead != '#') return false;
      while (!lexer->eof(lexer) && lexer->lookahead != '\n') lexer->advance(lexer, false);
      lexer->mark_end(lexer);
      lexer->result_symbol = DOC_COMMENT;
      return true;
    // The two same-line tokens are zero width. They only say that the gap
    // held no newline, and the bracket itself follows.
    case '(':
      lexer->mark_end(lexer);
      lexer->result_symbol = SAME_LINE_PAREN;
      return valid_symbols[SAME_LINE_PAREN] && same_line;
    case '"': return valid_symbols[RAW_STRING] && scan_raw_string(lexer);
    case '[': return scan_bracket(lexer, valid_symbols, same_line);
    // An @ on a fresh line opens an attribute, which the rule grammar reads.
    case '@':
      if (!valid_symbols[INFIX_AT] || !same_line) return false;
      lexer->advance(lexer, false);
      lexer->mark_end(lexer);
      lexer->result_symbol = INFIX_AT;
      return true;
    default:
      return is_word_start(lexer->lookahead) && scan_soft_word(lexer, valid_symbols, same_line);
  }
}

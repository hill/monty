/// <reference types="tree-sitter-cli/dsl" />

// The rules track crates/monty-syntax/src/parser.rs, which is the authority on
// what a program may say. This grammar accepts a little more than it does,
// because an editor has to colour a file that is still being typed.

// The expression ladder, lowest binding first, from Parser::expression down to
// Parser::postfix.
const PREC = {
  condition: 1,
  or: 2,
  and: 3,
  conf: 4,
  not: 5,
  compare: 6,
  xor: 7,
  bitand: 8,
  coalesce: 9,
  similar: 10,
  estimate: 11,
  shift: 12,
  additive: 13,
  multiplicative: 14,
  unary: 15,
  power: 16,
  postfix: 17,
};

// Types have their own ladder, from Parser::type_expr down to type_postfix. It
// sits above every expression, because `x as T` reads the longest type it can
// before the expression around it goes on.
const TYPE = {
  union: 21,
  and: 22,
  constrained: 23,
  postfix: 24,
  qualified: 25,
};

const KEYWORDS = [
  'let', 'fn', 'if', 'else', 'for', 'while', 'in', 'return', 'break', 'continue',
  'true', 'false', 'missing', 'and', 'or', 'not',
  'type', 'as', 'yield', 'test', 'assert', 'use', 'native', 'foreign',
  'match',
];

// An underscore separates digits, so it needs one on each side.
const DIGITS = choice(/\d(_?\d)*(\.(\d(_?\d)*)?)?/, /\.\d(_?\d)*/);

module.exports = grammar({
  name: 'monty',

  word: $ => $.identifier,

  extras: $ => [/\s/, $.comment, $.doc_comment],

  // The scanner decides these by position. Every word here is also an
  // ordinary name, and an operator among them has to sit on the line of the
  // expression it extends.
  externals: $ => [
    $._same_line_paren,
    $._same_line_bracket,
    $._type_bracket,
    $._infix_at,
    $._infix_to,
    $._infix_near,
    $._infix_within,
    $._infix_where,
    $._service,
    $._layer,
    $._provide,
    $._needs,
    $._before,
    $._after,
    $._fails,
    $.doc_comment,
    $.string_content,
    $._raw_string,
    $._error_sentinel,
  ],

  // An `if` that opens a statement reads as either form until its else.
  conflicts: $ => [
    [$.expr_stmt, $.braced_value],
  ],

  rules: {
    source_file: $ => repeat($._statement),

    // statements, from Parser::bare_statement

    _statement: $ => choice(
      $.let_stmt,
      $.let_pair,
      $.let_pattern,
      $.fn_def,
      $.type_decl,
      $.service_def,
      $.layer_def,
      $.hook,
      $.foreign_block,
      $.native_type,
      $.native_fn,
      $.use_stmt,
      $.test_def,
      $.assert_fails,
      $.assert_stmt,
      $.if_stmt,
      $.for_stmt,
      $.while_stmt,
      $.break_stmt,
      $.continue_stmt,
      $.yield_stmt,
      $.return_stmt,
      $.assign,
      $.expr_stmt,
    ),

    // `=> {}` in a match arm is an empty block, and the precedence says so.
    // Everywhere else a block sits where no expression is allowed.
    block: $ => prec(1, seq('{', repeat($._statement), '}')),

    let_stmt: $ => seq(
      'let',
      field('name', $.identifier),
      optional(seq(':', field('type', $._type))),
      '=',
      field('value', $._expression),
    ),

    // Two names take an `as` conversion and collect the rows it could not
    // read into the second.
    let_pair: $ => seq(
      'let',
      field('name', $.identifier),
      ',',
      field('issues', $.identifier),
      '=',
      field('value', $._expression),
    ),

    let_pattern: $ => seq(
      'let',
      field('pattern', $._destructure),
      '=',
      field('value', $._expression),
    ),

    // One rule for the run, so that the parser need not know what follows
    // an attribute until it gets there.
    _attributes: $ => repeat1($.attribute),

    attribute: $ => seq(
      '@',
      field('name', $._field_name),
      repeat(seq('.', field('name', $._field_name))),
      optional(field('arguments', $.argument_list)),
    ),

    fn_def: $ => seq(
      optional($._attributes),
      'fn',
      field('name', $.identifier),
      optional(field('type_parameters', $.type_parameters)),
      field('parameters', $.parameter_list),
      optional(seq('->', field('return_type', $._type))),
      optional(field('needs', $.needs_clause)),
      field('body', $._fn_body),
    ),

    needs_clause: $ => seq(
      alias($._needs, 'needs'),
      '{',
      commaSep($._service_name),
      '}',
    ),

    _service_name: $ => choice(
      alias($.identifier, $.type_identifier),
      $.qualified_type,
    ),

    _fn_body: $ => choice($.block, $.arrow_body),

    arrow_body: $ => seq('=>', $._expression),

    service_def: $ => seq(
      optional($._attributes),
      alias($._service, 'service'),
      field('name', alias($.identifier, $.type_identifier)),
      optional(seq('default', field('default', $._service_name))),
      '{',
      repeat($.service_op),
      '}',
    ),

    // An operation is a signature. A layer holds the body.
    service_op: $ => seq(
      optional($._attributes),
      'fn',
      field('name', $.identifier),
      optional(field('type_parameters', $.type_parameters)),
      field('parameters', $.parameter_list),
      optional(seq('->', field('return_type', $._type))),
      optional(field('needs', $.needs_clause)),
    ),

    layer_def: $ => seq(
      optional($._attributes),
      alias($._layer, 'layer'),
      field('name', alias($.identifier, $.type_identifier)),
      optional(field('parameters', $.parameter_list)),
      ':',
      field('service', $._service_name),
      field('body', $.layer_body),
    ),

    layer_body: $ => seq(
      '{',
      repeat(choice($.let_stmt, $.let_pattern, $.fn_def)),
      '}',
    ),

    type_decl: $ => seq(
      optional($._attributes),
      'type',
      field('name', alias($.identifier, $.type_identifier)),
      optional(field('type_parameters', $.type_parameters)),
      '=',
      field('value', $._type),
    ),

    type_parameters: $ => seq(
      '[',
      commaSep1($.type_parameter),
      ']',
    ),

    type_parameter: $ => seq(
      field('name', alias($.identifier, $.type_identifier)),
      optional(seq(':', field('bound', alias($.identifier, $.type_identifier)))),
    ),

    parameter_list: $ => seq('(', commaSep($.parameter), ')'),

    parameter: $ => choice(
      seq(
        field('name', $.identifier),
        optional(seq(':', field('type', $._type))),
        optional(seq('=', field('default', $._expression))),
      ),
      seq(field('pattern', $._destructure), ':', field('type', $._type)),
    ),

    hook: $ => seq(
      field('when', alias(choice($._before, $._after), $.hook_keyword)),
      field('body', $.block),
    ),

    foreign_block: $ => seq(
      'foreign',
      field('library', $.string),
      '{',
      repeat(choice($.foreign_struct, $.foreign_fn)),
      '}',
    ),

    foreign_struct: $ => seq(
      alias('struct', $.foreign_keyword),
      field('name', alias($.identifier, $.type_identifier)),
      '{',
      commaSep($.foreign_field),
      '}',
    ),

    foreign_field: $ => seq(
      field('name', $._field_name),
      ':',
      field('type', $._foreign_type),
    ),

    foreign_fn: $ => seq(
      'fn',
      field('name', $.identifier),
      '(',
      commaSep($.foreign_parameter),
      ')',
      optional(seq('->', field('return_type', $._foreign_type))),
    ),

    // A C signature transcribed from a header carries types and no names.
    foreign_parameter: $ => choice(
      seq(field('name', $._field_name), ':', field('type', $._foreign_type)),
      field('type', $._foreign_type),
    ),

    _foreign_type: $ => choice(
      alias($.identifier, $.type_identifier),
      $.foreign_callback,
    ),

    foreign_callback: $ => seq(
      'fn',
      '(',
      commaSep($.foreign_parameter),
      ')',
      optional(seq('->', field('return_type', $._foreign_type))),
    ),

    native_type: $ => seq(
      'native',
      'type',
      field('name', alias($.identifier, $.type_identifier)),
    ),

    native_fn: $ => seq(
      'native',
      'fn',
      field('name', $.identifier),
      optional(field('type_parameters', $.type_parameters)),
      field('parameters', $.parameter_list),
      optional(seq('->', field('return_type', $._type))),
      optional(field('needs', $.needs_clause)),
    ),

    use_stmt: $ => seq(
      'use',
      field('path', $.string),
      optional(seq('as', field('alias', $.identifier))),
    ),

    test_def: $ => seq(
      'test',
      field('name', $.string),
      optional(seq(
        'for',
        choice(field('variable', $.identifier), field('pattern', $._destructure)),
        'in',
        field('cases', $._expression),
      )),
      field('body', $.block),
    ),

    assert_stmt: $ => seq('assert', field('condition', $._expression)),

    assert_fails: $ => seq(
      'assert',
      alias($._fails, $.fails_keyword),
      field('body', $.block),
    ),

    if_stmt: $ => prec.right(seq(
      'if',
      field('condition', $._expression),
      field('consequence', $.block),
      optional(seq('else', field('alternative', choice($.if_stmt, $.block)))),
    )),

    for_stmt: $ => seq(
      'for',
      choice(field('variable', $.identifier), field('pattern', $._destructure)),
      'in',
      field('iterable', $._expression),
      field('body', $.block),
    ),

    while_stmt: $ => seq(
      'while',
      field('condition', $._expression),
      field('body', $.block),
    ),

    break_stmt: _ => 'break',

    continue_stmt: _ => 'continue',

    yield_stmt: $ => seq('yield', field('value', $._expression)),

    return_stmt: $ => prec.right(seq('return', optional(field('value', $._expression)))),

    assign: $ => seq(
      field('left', $._expression),
      '=',
      field('right', $._expression),
    ),

    expr_stmt: $ => $._expression,

    // expressions, from Parser::expression down

    _expression: $ => choice(
      $.identifier,
      $.number,
      $.duration,
      $.string,
      $.boolean,
      $.missing,
      $.hole,
      $.binary,
      $.near,
      $.unary,
      $.call,
      $.method_call,
      $.pipe,
      $.attr,
      $.index,
      $.slice,
      $.pick,
      $.cast,
      $.list_lit,
      $.tuple_lit,
      $.record_lit,
      $.parenthesized,
      $.match_expr,
      $.if_expr,
      $.provide_expr,
      $.fn_expr,
    ),

    // `within` closes the comparison, so `a near b within c` is one node
    // and not a near against a comparison of its own.
    near: $ => prec.left(PREC.compare, seq(
      field('left', $._expression),
      alias($._infix_near, 'near'),
      field('right', $._expression),
      optional(seq(alias($._infix_within, 'within'), field('within', $._expression))),
    )),

    binary: $ => choice(
      ...[
        ['|', PREC.condition],
        ['or', PREC.or],
        ['and', PREC.and],
        [alias($._infix_at, '@'), PREC.conf],
        ['^', PREC.xor],
        ['&', PREC.bitand],
        ['~', PREC.similar],
        [alias($._infix_to, 'to'), PREC.estimate],
        ['<<', PREC.shift],
        ['>>', PREC.shift],
        ['+', PREC.additive],
        ['-', PREC.additive],
        ['*', PREC.multiplicative],
        ['/', PREC.multiplicative],
        ['%', PREC.multiplicative],
        ['==', PREC.compare],
        ['!=', PREC.compare],
        ['<', PREC.compare],
        ['<=', PREC.compare],
        ['>', PREC.compare],
        ['>=', PREC.compare],
        ['in', PREC.compare],
      ].map(([operator, precedence]) => prec.left(precedence, seq(
        field('left', $._expression),
        field('operator', operator),
        field('right', $._expression),
      ))),
      prec.right(PREC.coalesce, seq(
        field('left', $._expression),
        field('operator', '??'),
        field('right', $._expression),
      )),
      // Tighter than a minus on its left and looser than one on its right,
      // so `-x ** 2` is `-(x ** 2)` and `x ** -1` needs no brackets.
      prec.right(PREC.power, seq(
        field('left', $._expression),
        field('operator', '**'),
        field('right', $._expression),
      )),
    ),

    unary: $ => choice(
      prec.right(PREC.not, seq(field('operator', 'not'), field('operand', $._expression))),
      prec.right(PREC.unary, seq(field('operator', choice('-', '~')), field('operand', $._expression))),
    ),

    call: $ => prec(PREC.postfix, seq(
      field('function', $._expression),
      $._same_line_paren,
      field('arguments', $.argument_list),
    )),

    // A name after `.` with a paren behind it is always a method, never a
    // call on the attribute it would otherwise read. `?.` hands on a missing
    // value in place of the member.
    method_call: $ => prec(PREC.postfix + 1, seq(
      field('object', $._expression),
      choice('.', '?.'),
      field('method', $._field_name),
      $._same_line_paren,
      field('arguments', $.argument_list),
    )),

    // A suffix, not a binary operator, so it groups exactly as `.` does
    // and chains left to right without a precedence of its own. Brackets
    // are optional, and where they appear the `call` rule supplies them,
    // the same way `attr` and `call` between them spell a method call.
    // Right associativity keeps a dotted target whole: reducing early
    // would leave `x |> std.g` as an attr of the pipe, not a pipe onto
    // `std.g`.
    pipe: $ => prec.right(PREC.postfix + 1, seq(
      field('value', $._expression),
      '|>',
      field('function', $.identifier),
      repeat(seq('.', field('name', $._field_name))),
    )),

    attr: $ => prec(PREC.postfix, seq(
      field('object', $._expression),
      choice('.', '?.'),
      field('name', $._field_name),
    )),

    index: $ => prec(PREC.postfix, seq(
      field('object', $._expression),
      $._same_line_bracket,
      '[',
      field('index', $._expression),
      ']',
    )),

    slice: $ => prec(PREC.postfix, seq(
      field('object', $._expression),
      $._same_line_bracket,
      '[',
      optional(field('start', $._expression)),
      ':',
      optional(field('stop', $._expression)),
      ']',
    )),

    // Two keys read a grid, one axis each, and either axis takes a span.
    // The span is a node here because a field pair per axis would not say
    // which end belongs to which.
    pick: $ => prec(PREC.postfix, seq(
      field('object', $._expression),
      $._same_line_bracket,
      '[',
      field('x', $._subscript_key),
      ',',
      field('y', $._subscript_key),
      ']',
    )),

    _subscript_key: $ => choice($._expression, $.span),

    span: $ => choice(
      seq(field('start', $._expression), ':', optional(field('stop', $._expression))),
      seq(':', optional(field('stop', $._expression))),
    ),

    cast: $ => prec(PREC.postfix, seq(
      field('value', $._expression),
      'as',
      optional(field('optional', '?')),
      field('type', $._type),
    )),

    argument_list: $ => seq(
      '(',
      commaSep(choice($.named_argument, $._expression)),
      ')',
    ),

    named_argument: $ => seq(
      field('name', $._field_name),
      ':',
      field('value', $._expression),
    ),

    list_lit: $ => seq('[', commaSep($._expression), ']'),

    record_lit: $ => seq(
      '{',
      commaSep(choice($.record_entry, $.spread)),
      '}',
    ),

    record_entry: $ => seq(
      field('name', choice($._field_name, $.string)),
      ':',
      field('value', $._expression),
    ),

    spread: $ => seq('...', $._expression),

    parenthesized: $ => seq('(', $._expression, ')'),

    // The comma is the whole difference from a parenthesized expression.
    tuple_lit: $ => seq('(', $._expression, ',', commaSep($._expression), ')'),

    match_expr: $ => seq(
      'match',
      field('subject', $._expression),
      '{',
      repeat1($.match_arm),
      '}',
    ),

    match_arm: $ => seq(
      field('pattern', $._pattern),
      optional(seq('if', field('guard', $._expression))),
      '=>',
      // No statement starts with a spread or a name and a colon, so a brace
      // with either behind it is a record and any other brace is a block.
      field('body', choice($.block, $._expression)),
      optional(','),
    ),

    // The value form of `if`. Each brace holds one expression rather than a
    // block, and the else is not optional, because the whole thing has to
    // produce something. Where both readings fit, the statement wins.
    if_expr: $ => prec.dynamic(-1, seq(
      'if',
      field('condition', $._expression),
      field('consequence', $.braced_value),
      'else',
      field('alternative', choice($.if_expr, $.braced_value)),
    )),

    braced_value: $ => seq('{', $._expression, '}'),

    provide_expr: $ => seq(
      alias($._provide, 'provide'),
      field('layer', $._expression),
      repeat(seq(',', field('layer', $._expression))),
      field('body', $.block),
    ),

    fn_expr: $ => seq(
      'fn',
      field('parameters', $.parameter_list),
      optional(seq('->', field('return_type', $._type))),
      field('body', $._fn_body),
    ),

    // patterns, from Parser::pattern_base

    _pattern: $ => choice(
      $.pattern_bind,
      $.pattern_literal,
      $.pattern_record,
      $.pattern_list,
      $.pattern_tuple,
      $.pattern_or,
    ),

    // Only a record, a list or a tuple destructures outside a match arm,
    // which is what makes `let x = ...` a plain binding rather than a
    // pattern.
    _destructure: $ => choice($.pattern_record, $.pattern_list, $.pattern_tuple),

    pattern_or: $ => prec.left(seq($._pattern, 'or', $._pattern)),

    pattern_bind: $ => $.identifier,

    pattern_literal: $ => choice(
      $.number,
      $.duration,
      $.string,
      $.boolean,
      $.missing,
      seq('-', choice($.number, $.duration)),
    ),

    pattern_record: $ => seq(
      '{',
      commaSep(choice($.pattern_field, $.pattern_rest)),
      '}',
    ),

    // A bare field name binds a variable of that name.
    pattern_field: $ => seq(
      field('name', $._field_name),
      optional(seq(':', field('pattern', $._pattern))),
    ),

    pattern_list: $ => seq(
      '[',
      commaSep(choice($._pattern, $.pattern_rest)),
      ']',
    ),

    // Every position is named, so no rest.
    pattern_tuple: $ => seq(
      '(',
      $._pattern,
      repeat1(seq(',', $._pattern)),
      optional(','),
      ')',
    ),

    pattern_rest: $ => seq('...', field('name', $.identifier)),

    // types, from Parser::type_expr

    _type: $ => choice(
      $.union_type,
      $.and_type,
      $.refined_type,
      $.membership_type,
      $.optional_type,
      $.list_type,
      $.generic_type,
      $.qualified_type,
      $.fn_type,
      $.record_type,
      $.literal_type,
      $.tuple_type,
      $.parenthesized_type,
      alias($.identifier, $.type_identifier),
    ),

    union_type: $ => prec.left(TYPE.union, seq($._type, 'or', $._type)),

    and_type: $ => prec.left(TYPE.and, seq($._type, '&', $._type)),

    // `where` binds to the type before it, and then the predicate runs as far
    // as an expression can.
    refined_type: $ => seq(
      prec(TYPE.constrained, seq(
        field('base', $._type),
        alias($._infix_where, 'where'),
      )),
      prec(-1, field('predicate', $._expression)),
    ),

    membership_type: $ => prec.left(TYPE.constrained, seq(
      field('base', $._type),
      'in',
      '[',
      commaSep1($.literal_type),
      ']',
    )),

    optional_type: $ => prec(TYPE.postfix, seq($._type, '?')),

    // `T[]` arrives as one token. Split into '[' and ']' it needs two tokens
    // of lookahead to tell a list of T from an application of a generic T,
    // which is one more than the parser has.
    list_type: $ => prec(TYPE.postfix, seq($._type, alias($._empty_brackets, '[]'))),

    _empty_brackets: _ => token(seq('[', /\s*/, ']')),

    // `num[m]` reads as a generic like any other. Only a unit with an
    // operator in it, `num[m/s^2]`, needs a shape of its own. The scanner
    // supplies the bracket, because `x as Map[str, num]` would otherwise read
    // as an index into `x as Map`.
    generic_type: $ => prec(TYPE.postfix, seq(
      field('name', choice(alias($.identifier, $.type_identifier), $.qualified_type)),
      alias($._type_bracket, '['),
      choice(commaSep1($._type), $.unit),
      ']',
    )),

    unit: $ => choice(
      seq(choice($._unit_power, $.number), repeat1(seq(choice('*', '/'), $._unit_power))),
      seq($.identifier, '^', $.number),
    ),

    _unit_power: $ => prec.right(seq($.identifier, optional(seq('^', $.number)))),

    // A type reached through a module namespace travels as one dotted name.
    qualified_type: $ => prec.right(TYPE.qualified, seq(
      repeat1(prec(TYPE.qualified, seq(field('namespace', $.identifier), '.'))),
      field('name', alias($.identifier, $.type_identifier)),
    )),

    fn_type: $ => seq(
      'fn',
      '(',
      commaSep($._type),
      ')',
      '->',
      field('return_type', $._type),
    ),

    record_type: $ => seq('{', commaSep($.record_type_field), '}'),

    record_type_field: $ => seq(
      field('name', $._field_name),
      ':',
      field('type', $._type),
      optional(seq('=', field('default', $._literal))),
    ),

    literal_type: $ => choice($.number, $.string, $.boolean),

    parenthesized_type: $ => seq('(', $._type, ')'),

    tuple_type: $ => seq('(', $._type, repeat1(seq(',', $._type)), ')'),

    _literal: $ => choice(
      $.number,
      $.duration,
      $.string,
      $.boolean,
      seq('-', choice($.number, $.duration)),
    ),

    // tokens

    // Parser::field takes a keyword here, because a name in this
    // position cannot be anything else and `type` is a real column.
    _field_name: $ => choice(
      $.identifier,
      alias(choice(...KEYWORDS), $.identifier),
    ),

    identifier: _ => /[\p{Alphabetic}_][\p{Alphabetic}\p{N}_]*/,

    number: _ => token(seq(DIGITS, optional(/[eE][+-]?\d+/))),

    duration: _ => token(seq(DIGITS, 's')),

    boolean: _ => choice('true', 'false'),

    missing: _ => 'missing',

    hole: _ => '?',

    // Every string but a raw one is a template. Only `${` opens an interpolation, so a
    // lone `$` is text and the scanner hands it back as content.
    string: $ => choice($._raw_string, seq(
      '"',
      repeat(choice($.escape_sequence, $.interpolation, $.string_content)),
      '"',
    )),

    interpolation: $ => seq('${', $._expression, '}'),

    escape_sequence: _ => token.immediate(seq(
      '\\',
      choice(
        /[ntr0"\\$]/,
        /u[0-9a-fA-F]{4}/,
        /x[0-9a-fA-F]{2}/,
      ),
    )),

    // The scanner takes a ## that opens its line as documentation. Any other #
    // is a remark, a trailing ## included.
    comment: _ => token(seq('#', /[^\n]*/)),
  },
});

function commaSep(rule) {
  return optional(commaSep1(rule));
}

function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)), optional(','));
}

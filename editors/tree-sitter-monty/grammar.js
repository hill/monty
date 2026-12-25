/// <reference types="tree-sitter-cli/dsl" />

// The rules track monty/parser.py. Where a node name here differs from the
// AST class there, the AST name wins, so a query written against this grammar
// reads the same way the compiler does.

// The expression ladder, lowest binding first, from Parser.expression down to
// Parser.postfix.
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
  postfix: 16,
};

// Types have their own ladder, from Parser.type_expr down to type_postfix.
const TYPE = {
  union: 1,
  and: 2,
  constrained: 3,
  postfix: 4,
  qualified: 5,
};

const KEYWORDS = [
  'let', 'fn', 'if', 'else', 'for', 'while', 'in', 'return', 'break', 'continue',
  'true', 'false', 'missing', 'and', 'or', 'not',
  'type', 'as', 'yield', 'test', 'assert', 'use', 'native', 'foreign',
  'match',
];

const DIGITS = choice(/\d+(\.\d+)?/, /\.\d+/);

module.exports = grammar({
  name: 'monty',

  word: $ => $.identifier,

  extras: $ => [/\s/, $.comment, $.doc_comment],

  externals: $ => [
    $._no_newline,
    $.string_content,
    $._error_sentinel,
  ],

  // Types, patterns and expressions share notation. A record is `{a: 1}`
  // written three ways, and `@` takes either a confidence or a list type, so
  // the LR automaton needs GLR to settle these at parse time.
  conflicts: $ => [
    [$._expression, $._type],
    [$._expression, $.literal_type],
    [$.record_lit, $.record_type],
    [$.parameter_list, $.fn_type],
    [$.parameter, $._type],
    [$.pattern_bind, $._type],
    [$.pattern_literal, $.literal_type],
    [$.pattern_record, $.record_type],
    [$._expression, $._sift_base],
    [$.expr_stmt, $.braced_value],
    [$.attr, $.method_call],
  ],

  rules: {
    source_file: $ => repeat($._statement),

    // statements, from Parser.bare_statement

    _statement: $ => choice(
      $.let_stmt,
      $.let_pair,
      $.let_pattern,
      $.fn_def,
      $.type_decl,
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

    // Braces after `=>` open a block, so a record result there needs parens.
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

    fn_def: $ => seq(
      'fn',
      field('name', $.identifier),
      optional(field('type_parameters', $.type_parameters)),
      field('parameters', $.parameter_list),
      optional(seq('->', field('return_type', $._type))),
      field('body', $._fn_body),
    ),

    _fn_body: $ => choice($.block, $.arrow_body),

    arrow_body: $ => seq('=>', $._expression),

    type_decl: $ => seq(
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

    // `before` and `after` stay ordinary names everywhere else, so only a
    // brace on their heels makes them a hook.
    hook: $ => prec(2, seq(
      field('when', alias(choice('before', 'after'), $.hook_keyword)),
      field('body', $.block),
    )),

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

    assert_fails: $ => prec(2, seq(
      'assert',
      alias('fails', $.fails_keyword),
      field('body', $.block),
    )),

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

    // expressions, from Parser.expression down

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
      $.sift,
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
      $.fn_expr,
    ),

    // `within` closes the comparison, so `a near b within c` is one node
    // and not a near against a comparison of its own.
    near: $ => prec.left(PREC.compare, seq(
      field('left', $._expression),
      'near',
      field('right', $._expression),
      optional(seq('within', field('within', $._expression))),
    )),

    binary: $ => choice(
      ...[
        ['|', PREC.condition],
        ['or', PREC.or],
        ['and', PREC.and],
        ['@', PREC.conf],
        ['^', PREC.xor],
        ['&', PREC.bitand],
        ['~', PREC.similar],
        ['to', PREC.estimate],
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
    ),

    unary: $ => choice(
      prec.right(PREC.not, seq(field('operator', 'not'), field('operand', $._expression))),
      prec.right(PREC.unary, seq(field('operator', choice('-', '~')), field('operand', $._expression))),
    ),

    // A list type after @ sifts rows out of a collection; any other operand
    // is a confidence level, which is why this shares @ with binary.
    sift: $ => prec.left(PREC.conf, seq(
      field('rows', $._expression),
      '@',
      field('type', alias($._sift_type, $.list_type)),
    )),

    // Parser.sift_type only commits when the operand parses as a list type,
    // so the shapes that reach here are narrower than a type anywhere else.
    _sift_type: $ => choice(
      seq($._sift_base, alias($._empty_brackets, '[]')),
      seq(alias('list', $.type_identifier), '[', $._type, ']'),
    ),

    _sift_base: $ => choice(
      alias($.identifier, $.type_identifier),
      $.record_type,
      $.generic_type,
      $.qualified_type,
      alias($._sift_type, $.list_type),
    ),

    call: $ => prec(PREC.postfix, seq(
      field('function', $._expression),
      $._no_newline,
      field('arguments', $.argument_list),
    )),

    // A name after `.` with a paren behind it is always a method, never a
    // call on the attribute it would otherwise read. The paren has to open
    // on the same line for the same reason a plain call does, so without
    // the marker this loses every method to `call` over `attr`. A bracket on
    // the same line opens an index instead, `t.x[0]`, and only the character
    // after the marker says which, so both readings stay open until then.
    method_call: $ => prec.dynamic(1, prec(PREC.postfix, seq(
      field('object', $._expression),
      '.',
      field('method', $._field_name),
      $._no_newline,
      field('arguments', $.argument_list),
    ))),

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
      '.',
      field('name', $._field_name),
    )),

    index: $ => prec(PREC.postfix, seq(
      field('object', $._expression),
      $._no_newline,
      '[',
      field('index', $._expression),
      ']',
    )),

    slice: $ => prec(PREC.postfix, seq(
      field('object', $._expression),
      $._no_newline,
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
      $._no_newline,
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
      field('name', $.identifier),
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

    // The comma is the whole difference from a parenthesized expression,
    // so there is no one-position tuple.
    tuple_lit: $ => seq(
      '(',
      $._expression,
      repeat1(seq(',', $._expression)),
      optional(','),
      ')',
    ),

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
      // A brace after => opens a block, so a record result needs parens.
      field('body', choice(prec(1, $.block), $._expression)),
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

    fn_expr: $ => seq(
      'fn',
      field('parameters', $.parameter_list),
      optional(seq('->', field('return_type', $._type))),
      field('body', $._fn_body),
    ),

    // patterns, from Parser.pattern_base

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

    // types, from Parser.type_expr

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

    refined_type: $ => prec.left(TYPE.constrained, seq(
      field('base', $._type),
      'where',
      field('predicate', $._expression),
    )),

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
    list_type: $ => prec(TYPE.postfix, choice(
      seq($._type, alias($._empty_brackets, '[]')),
      seq(alias('list', $.type_identifier), '[', $._type, ']'),
    )),

    _empty_brackets: _ => token(seq('[', ']')),

    // `num[m]` reads as a generic like any other. Only a unit with an
    // operator in it, `num[m/s^2]`, needs a shape of its own.
    generic_type: $ => prec(TYPE.postfix, seq(
      field('name', choice(alias($.identifier, $.type_identifier), $.qualified_type)),
      '[',
      choice(commaSep1($._type), $.unit),
      ']',
    )),

    unit: $ => choice(
      seq(choice($._unit_power, $.number), repeat1(seq(choice('*', '/'), $._unit_power))),
      seq($.identifier, '^', $.number),
    ),

    _unit_power: $ => prec.right(seq($.identifier, optional(seq('^', $.number)))),

    // A type reached through a module namespace travels as one dotted name.
    qualified_type: $ => prec(TYPE.qualified, seq(
      field('namespace', $.identifier),
      '.',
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

    // Parser.expect_field takes a keyword here, because a name in this
    // position cannot be anything else and `type` is a real column.
    _field_name: $ => choice(
      $.identifier,
      alias(choice(...KEYWORDS), $.identifier),
    ),

    identifier: _ => /[A-Za-z_][A-Za-z0-9_]*/,

    number: _ => token(DIGITS),

    duration: _ => token(seq(DIGITS, 's')),

    boolean: _ => choice('true', 'false'),

    missing: _ => 'missing',

    hole: _ => '?',

    // Every string is a template. Only `${` opens an interpolation, so a
    // lone `$` is text and the scanner hands it back as content.
    string: $ => seq(
      '"',
      repeat(choice($.escape_sequence, $.interpolation, $.string_content)),
      '"',
    ),

    interpolation: $ => seq('${', $._expression, '}'),

    escape_sequence: _ => token.immediate(seq(
      '\\',
      choice(
        /[ntr0"\\$]/,
        /u[0-9a-fA-F]{4}/,
        /x[0-9a-fA-F]{2}/,
      ),
    )),

    // A line-leading ## reaches the parser as documentation; a single # is a
    // remark the lexer drops.
    doc_comment: _ => token(prec(1, seq('##', /[^\n]*/))),

    comment: _ => token(seq('#', /[^\n]*/)),
  },
});

function commaSep(rule) {
  return optional(commaSep1(rule));
}

function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)), optional(','));
}

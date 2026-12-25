[
  (source_file)
  (block)
  (fn_def)
  (fn_expr)
  (native_fn)
  (service_op)
  (layer_def)
  (for_stmt)
  (test_def)
  (match_arm)
] @local.scope

(let_stmt name: (identifier) @local.definition.variable)
(let_pair name: (identifier) @local.definition.variable)
(let_pair issues: (identifier) @local.definition.variable)
(for_stmt variable: (identifier) @local.definition.variable)
(test_def variable: (identifier) @local.definition.variable)
(pattern_bind (identifier) @local.definition.variable)
(pattern_rest name: (identifier) @local.definition.variable)

(parameter name: (identifier) @local.definition.parameter)

(fn_def name: (identifier) @local.definition.function)
(native_fn name: (identifier) @local.definition.function)

(type_decl name: (type_identifier) @local.definition.type)
(service_def name: (type_identifier) @local.definition.type)
(layer_def name: (type_identifier) @local.definition.type)
(type_parameter name: (type_identifier) @local.definition.type)

(identifier) @local.reference

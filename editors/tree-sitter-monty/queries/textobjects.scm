(fn_def
  body: (_) @function.inside) @function.around

(fn_expr
  body: (_) @function.inside) @function.around

(native_fn) @function.around
(foreign_fn) @function.around
(service_op) @function.around

(type_decl
  value: (_) @class.inside) @class.around

(record_type) @class.inside

(foreign_struct) @class.around

(service_def) @class.around

(layer_def
  body: (_) @class.inside) @class.around

(test_def
  body: (block) @test.inside) @test.around

(parameter_list
  ((parameter) @parameter.inside . ","? @parameter.around))

(parameter_list
  (","? @parameter.around . (parameter) @parameter.inside))

(argument_list
  ((_) @parameter.inside . ","? @parameter.around))

(foreign_parameter) @parameter.inside

(match_arm) @entry.around
(record_entry) @entry.inside
(record_type_field) @entry.inside

[
  (comment)
  (doc_comment)
] @comment.inside

(comment)+ @comment.around
(doc_comment)+ @comment.around

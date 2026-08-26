;;; monty-mode.el --- Major mode for monty  -*- lexical-binding: t; -*-

;; Author: Tom Hill
;; Keywords: languages
;; Package-Requires: ((emacs "26.1"))

;;; Commentary:

;; Font locking and indentation for monty source files, which end in .mt.

;;; Code:

(defvar monty-mode-syntax-table
  (let ((table (make-syntax-table)))
    (modify-syntax-entry ?_ "_" table)
    (modify-syntax-entry ?# "<" table)
    (modify-syntax-entry ?\n ">" table)
    (modify-syntax-entry ?\" "\"" table)
    (modify-syntax-entry ?\\ "\\" table)
    (modify-syntax-entry ?' "." table)
    table)
  "Syntax table for `monty-mode'.")

(defconst monty--keywords
  '("let" "test" "assert" "break" "return" "yield")
  "Words that introduce a statement.")

(defconst monty--storage
  '("fn" "type" "use" "native" "foreign" "struct")
  "Words that declare a name.")

(defconst monty--control
  '("if" "else" "for" "while" "match")
  "Words that branch or loop.")

(defconst monty--operators
  '("and" "or" "not" "in" "as" "to" "where" "fails")
  "Words that operate on values.")

(defconst monty--constants
  '("true" "false" "missing")
  "Literal values written as words.")

(defconst monty--types
  '("num" "str" "bool" "dur" "nil" "ptr" "cell" "i32" "i64" "f64" "cstr"
    "View" "Json" "Socket" "Image" "Region" "Audio" "Transcript" "Video"
    "Clip" "list" "Dist" "Stream")
  "Types the language supplies.")

(defconst monty--builtins
  '("abs" "audio" "bernoulli" "boxplot" "cell" "cell_ptr" "cell_str" "choice"
    "chr" "connect" "density" "ess" "fail" "fields" "files" "floor" "gauss"
    "given" "hist" "image" "is_null" "json" "json_at" "json_names"
    "json_object" "json_of" "json_str" "json_text" "len" "max" "mean" "min"
    "near" "null" "num" "observe" "ord" "p" "print" "prob" "ptr_of" "range"
    "read" "round" "sample" "sd" "seed" "serve" "slider" "stdin" "str" "sum"
    "tail" "uniform" "video" "watch")
  "Functions available without an import.")

(defconst monty-font-lock-keywords
  `((,(concat "\\_<" (regexp-opt monty--control t) "\\_>") . font-lock-keyword-face)
    (,(concat "\\_<" (regexp-opt monty--keywords t) "\\_>") . font-lock-keyword-face)
    (,(concat "\\_<" (regexp-opt monty--storage t) "\\_>") . font-lock-keyword-face)
    (,(concat "\\_<" (regexp-opt monty--operators t) "\\_>") . font-lock-builtin-face)
    (,(concat "\\_<" (regexp-opt monty--constants t) "\\_>") . font-lock-constant-face)
    (,(concat "\\_<" (regexp-opt monty--types t) "\\_>") . font-lock-type-face)
    ("\\_<fn[ \t]+\\([A-Za-z_][A-Za-z0-9_]*\\)" 1 font-lock-function-name-face)
    ("\\_<type[ \t]+\\([A-Za-z_][A-Za-z0-9_]*\\)" 1 font-lock-type-face)
    (,(concat "\\_<" (regexp-opt monty--builtins t) "\\_>[ \t]*(")
     1 font-lock-builtin-face)
    ("\\_<\\([A-Za-z_][A-Za-z0-9_]*\\)[ \t]*(" 1 font-lock-function-name-face)
    ("\\_<[A-Z][A-Za-z0-9_]*\\_>" . font-lock-type-face)
    ;; The duration pattern has to precede the number pattern, or the digits
    ;; match first and the trailing s is left over.
    ("\\_<\\(?:[0-9]+\\(?:\\.[0-9]+\\)?\\|\\.[0-9]+\\)s\\_>" . font-lock-constant-face)
    ("\\_<\\(?:[0-9]+\\(?:\\.[0-9]+\\)?\\|\\.[0-9]+\\)" . font-lock-constant-face)
    ;; Sift, pipe, similarity, coalesce and the two arrows.
    ("\\(??\\|[~@|]\\|->\\|=>\\)" . font-lock-negation-char-face)
    ;; The syntax table has already painted this as a comment, so overriding
    ;; is the only way to separate the documented form from the aside.
    ("^[ \t]*\\(##.*\\)$" 1 font-lock-doc-face t))
  "Font lock rules for `monty-mode'.")

(defvar monty-indent-offset 2
  "Columns per level of indentation.")

(defun monty-indent-line ()
  "Indent the current line to the bracket depth it opens at."
  (interactive)
  (let* ((closing (save-excursion
                    (beginning-of-line)
                    (looking-at "[ \t]*[])}]")))
         (depth (save-excursion
                  (beginning-of-line)
                  (car (syntax-ppss))))
         (target (max 0 (* monty-indent-offset (if closing (1- depth) depth)))))
    (if (<= (current-column) (current-indentation))
        (indent-line-to target)
      (save-excursion (indent-line-to target)))))

;;;###autoload
(define-derived-mode monty-mode prog-mode "monty"
  "Major mode for editing monty source."
  :syntax-table monty-mode-syntax-table
  (setq-local font-lock-defaults '(monty-font-lock-keywords))
  (setq-local comment-start "# ")
  (setq-local comment-start-skip "#+[ \t]*")
  (setq-local comment-end "")
  (setq-local indent-line-function #'monty-indent-line)
  (setq-local indent-tabs-mode nil)
  (setq-local tab-width monty-indent-offset)
  (setq-local electric-indent-chars
              (append "{}[]()" electric-indent-chars)))

;;;###autoload
(add-to-list 'auto-mode-alist '("\\.mt\\'" . monty-mode))

(provide 'monty-mode)

;;; monty-mode.el ends here

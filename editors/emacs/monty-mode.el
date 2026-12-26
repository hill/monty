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

;; The three regions below come from `just editor-words`. Edit its lists,
;; not these forms.
;; >>> generated: keywords
(defconst monty--keywords
  '("return" "yield" "let" "test" "assert")
  "Words that introduce a statement.")

(defconst monty--storage
  '("fn" "type" "use" "native" "foreign" "struct")
  "Words that declare a name.")

(defconst monty--control
  '("if" "else" "match" "for" "while" "break" "continue")
  "Words that branch or loop.")

(defconst monty--operators
  '("and" "or" "not" "in" "as" "fails" "near" "to" "where" "within")
  "Words that operate on values.")

(defconst monty--constants
  '("true" "false" "missing")
  "Literal values written as words.")
;; <<< generated

;; >>> generated: types
(defconst monty--types
  '("Audio" "Clip" "Colour" "Column" "Dist" "Image" "Json" "Map" "Region"
    "Seq" "Set" "Socket" "Stream" "Table" "Transcript" "Video" "View" "bool"
    "cell" "cstr" "dur" "f64" "i32" "i64" "list" "nil" "num" "ptr" "str")
  "Types the language supplies.")
;; <<< generated

;; >>> generated: builtins
(defconst monty--builtins
  '("Column" "Map" "Set" "Table" "abs" "audio" "bernoulli" "beside"
    "boxplot" "cell" "cell_ptr" "cell_str" "choice" "chr" "colour" "connect"
    "density" "ess" "fail" "fields" "files" "floor" "gauss" "given" "hist"
    "image" "is_null" "json" "json_object" "json_of" "json_text" "len" "max"
    "mean" "min" "null" "num" "observe" "ord" "p" "paint" "print" "prob"
    "ptr_of" "range" "read" "rgb" "round" "sample" "sd" "seed" "serve"
    "slider" "stdin" "str" "tail" "uniform" "video" "watch")
  "Functions available without an import.")
;; <<< generated

(defconst monty--reserved
  (append monty--keywords monty--storage monty--control monty--constants
          '("and" "or" "not" "in" "as"))
  "Words that cannot be the name after `provide'.")

(defun monty--match-provide (limit)
  "Find a `provide' that opens a block of layers, up to LIMIT.
Before anything but a name on the same line, the word is itself a name."
  (let (found)
    (while (and (not found)
                (re-search-forward
                 "\\_<\\(provide\\)[ \t]+\\([A-Za-z_][A-Za-z0-9_]*\\)" limit t))
      (setq found (not (member (match-string 2) monty--reserved))))
    found))

(defun monty--raw-strings (start end)
  "Mark the quotes of each raw string from START to END as its only ones.
Three quotes open and close it, and between them a quote, a # and a
backslash are text."
  (goto-char start)
  (when (nth 3 (syntax-ppss))
    (goto-char (nth 8 (syntax-ppss))))
  (while (re-search-forward "\"\"\"" end t)
    (let ((open (match-beginning 0)))
      (unless (nth 8 (save-excursion (syntax-ppss open)))
        (put-text-property open (1+ open) 'syntax-table (string-to-syntax "|"))
        (if (re-search-forward "\"\"\"+" nil t)
            (put-text-property (1- (point)) (point) 'syntax-table (string-to-syntax "|"))
          (goto-char (point-max)))))))

(defconst monty-font-lock-keywords
  `(;; An @ that opens its line is an attribute, and any other is a confidence.
    ("^[ \t]*\\(@[A-Za-z_][A-Za-z0-9_.]*\\)" 1 font-lock-preprocessor-face)
    ;; These words are ordinary names anywhere else, so each takes its colour
    ;; from what stands beside it.
    ("^[ \t]*\\(service\\|layer\\)[ \t]+\\([A-Za-z_][A-Za-z0-9_]*\\)"
     (1 font-lock-keyword-face) (2 font-lock-type-face))
    (monty--match-provide 1 font-lock-keyword-face)
    ("\\_<\\(needs\\)[ \t]*{" 1 font-lock-keyword-face)
    ("\\_<\\(default\\)[ \t]+[A-Za-z_][A-Za-z0-9_.]*[ \t]*{" 1 font-lock-keyword-face)
    ("\\_<[A-Za-z_][A-Za-z0-9_]*[ \t]*:[ \t]*\\(ord\\|lit\\|nums\\)[ \t]*[],]"
     1 font-lock-keyword-face)
    (,(concat "\\_<" (regexp-opt monty--control t) "\\_>") . font-lock-keyword-face)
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
    ("\\_<\\(?:[0-9][0-9_]*\\(?:\\.[0-9][0-9_]*\\)?\\|\\.[0-9][0-9_]*\\)s\\_>"
     . font-lock-constant-face)
    ("\\_<\\(?:[0-9][0-9_]*\\(?:\\.[0-9][0-9_]*\\)?\\|\\.[0-9][0-9_]*\\)\\(?:[eE][+-]?[0-9]+\\)?"
     . font-lock-constant-face)
    ;; Confidence, pipe, similarity, coalesce, the optional member, power and
    ;; the two arrows.
    ("\\(|>\\|\\?\\?\\|\\?\\.\\|\\*\\*\\|[~@|]\\|->\\|=>\\)" . font-lock-negation-char-face)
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
  (setq-local syntax-propertize-function #'monty--raw-strings)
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

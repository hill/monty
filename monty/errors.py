class MontyError(Exception):
    def __init__(self, message: str, line: int | None = None, hint: str | None = None):
        self.message = message
        self.line = line
        self.hint = hint
        super().__init__(message)

    def render(self) -> str:
        where = f" (line {self.line})" if self.line else ""
        out = f"error{where}: {self.message}"
        if self.hint:
            out += f"\n  try: {self.hint}"
        return out


class MontyCheckError(MontyError):
    """One or more static errors. message carries the first, diags all."""

    def __init__(self, diags: list):
        first = diags[0]
        super().__init__(first.message, first.line, first.hint)
        self.diags = diags

    def render(self) -> str:
        out = []
        for d in self.diags:
            line = f"error (line {d.line}, col {d.col}): {d.message}"
            if d.hint:
                line += f"\n  try: {d.hint}"
            out.append(line)
        return "\n".join(out)

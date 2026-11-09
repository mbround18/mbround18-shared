# Contract: CSV

- RFC 4180: fields separated by `,`, records end with CRLF (including the last), a header row first.
- A cell is quoted when it contains `,`, `"`, CR or LF; quotes inside are doubled.
- Defusing (OWASP, Decision 9) runs first: a cell whose first character is `=`, `+`, `-`, `@`, tab or CR gets a leading `'`.
- UTF-8, no BOM.

Lead column spec (Example A4): `met_at,name,company,email,phone,badge,follow,note,done`.
- `met_at`: `occurred_at` in the gathering's zone, `YYYY-MM-DD HH:MM:SS`.
- `badge`: the reading's `id`. `follow`: tags joined by a space. `done`: `yes` or empty.

| Input | Cell |
|---|---|
| `Acme, Inc.` | `"Acme, Inc."` |
| `say "hi"` | `"say ""hi"""` |
| `=HYPERLINK(1)` | `'=HYPERLINK(1)` |
| `+1 555` | `'+1 555` |
| `-2` | `'-2` |
| `@cmd` | `'@cmd` |
| `\tx` | `'\tx` (unquoted: tab needs no quoting) |
| `=1,2` | `"'=1,2"` |

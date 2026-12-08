# Text checks for member content

`mbr-textcheck` looks at short member text (a comment, a bio, a display name) and says what
kinds of things it contains: an email address, a phone number, a link, or a term from your
own word list. It never says what matched, so its answer can be stored, logged and shown to
moderators without spreading the content. This guide is for product owners and moderators;
crate wiring is in [`crates/mbr-textcheck/llms.md`](../../crates/mbr-textcheck/llms.md).

## What it finds

| Kind | Caught | Not caught on purpose |
|---|---|---|
| `email` | `name@host.com`, `name at host dot com`, `name (at) host (dot) com` | a plain "at" in a sentence |
| `phone` | seven or more digits with spaces, dots, dashes or brackets; digits spelled as words (`five oh three ...`) | year ranges such as `1999-2004`; six digits or fewer |
| `link` | `https://...`, `www.`, `name.com`, `name dot com` for common top-level domains | a full stop followed by a space |
| `word` | a term from your list, as a whole word | the same letters inside a longer word |
| `too_long` | text over 4096 bytes; only the first 4096 are checked | |

Before matching, text is folded so common disguises do not work: full-width and styled
letters, Cyrillic and Greek look-alikes, digits and symbols used as letters (`0`, `1`, `3`,
`4`, `5`, `@`, `$`), stretched letters (`zooorblat`) and letters spaced or dotted apart
(`z o r b l a t`, `z.o.r.b.l.a.t`).

## Your word list

The crate ships no list. Write your own, review it like code, and keep it in your repository.
One entry per line, a category, a tab, then the term. Lines starting with `#` are comments.

```text
# Reviewed by the community team on 2026-12-01.
threat	zorblat
doxxing	plonk vista
```

- A category is your own lowercase label: letters, digits, `_` and `-`. Choose labels you are
  happy to show to moderators, because they appear in findings.
- A term can be several words; they must appear together and in order.
- A malformed line stops the service at startup with its line number. The term itself never
  appears in the error, so the error is safe to put in logs.

## Using the results

- Treat a finding as a reason to hold the post for review or ask the author to rephrase, not
  as proof of intent. Short text is ambiguous, and band names and slang collide with lists.
- Store the kinds (and word categories) next to the post. Do not store or log the text next to
  them in a place the post itself would not be kept.
- The same check can run in the browser before submit, so members see the problem before they
  post.

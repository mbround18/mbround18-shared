# Signing in from a program on your own computer

`mbr-auth-native` signs a person in to an [`mbr-auth-server`](mcp-auth-server.md) host from a command-line tool, a local MCP server or a desktop app. The program contains no secret. The person signs in and approves in their own browser.

## Wire it up

1. Create a `NativeAuth` with the host, the resource the tokens are for, the scopes, the program's name and a folder. The person sees the name on the consent page.
2. Call `token()` before each request. It returns a token with at least a minute left.
3. If it returns `NeverSignedIn` or `NoLongerSignedIn`, call `sign_in()`, open or print `url()`, and call `finish()`.
4. If your API answers 401, call `token_after_refusal(&token)` and try the request once more.

The [crate documentation](../../crates/mbr-auth-native/llms.md) has this as code.

The host must allow dynamic registration, which `mbr-auth-server` does by default, and its address must be `https`, or `http` on the same computer.

## Tell the person what happened

| Error | What to say or do |
|---|---|
| `NeverSignedIn` | Ask them to sign in. |
| `NoLongerSignedIn` | Ask them to sign in again. The sign-in was revoked, ran out, or its file is damaged. |
| `Unreachable` | Try again later. They are still signed in. |
| `Declined`, `TimedOut` | Nothing changed. Offer to start again. |
| `RegistrationClosed` | The host's operator has turned off dynamic registration. |
| `Refused`, `ForeignEndpoint`, `WrongIssuer`, `InsecureOrigin` | Show the message. The host or its address is set up wrongly, or the answer wasn't from the host. |
| `Io` | Show the message. The folder or a local port couldn't be used. |

No error message contains a token, so all of them can be shown and logged. Don't log `SignIn::url()`.

## Share a sign-in between programs

Programs that use the same folder, host and resource share one sign-in. `mbr-auth-server` replaces the refresh token on every refresh, and ends the sign-in if an old one is used again. So the programs take turns: one refreshes, and the others wait and use its new token. This works between processes too.

Each resource has its own file, so programs that use different resources can share a folder.

## Keep the tokens safe

- On Linux and macOS, the crate creates the folder with mode `0700` and the files with `0600`. It doesn't change the mode of a folder that exists. On Windows, the files get the folder's permissions, so choose one in the person's profile.
- The tokens are not encrypted. Anyone who can read the person's files can use them.
- Keep the folder on a local disk. File locks may not work on a network share.
- Deleting the `.json` file makes the program forget the sign-in, but the grant stays on the host. To end it, revoke it there. A new sign-in doesn't end the earlier grant either.
- If a program is stopped, or the connection breaks, in the middle of a refresh, the new token can be lost. The person then has to sign in again.

# mbr-auth-native

Sign a person in to an `mbr-auth-server` host from a program on their own computer, and share the tokens between programs.

```toml
[dependencies]
mbr-auth-native = { git = "https://github.com/mbround18/mbround18-shared", tag = "v0.6.7" }
```

`NativeAuth::sign_in` gives an address to open in the browser and waits for the person. `NativeAuth::token` then returns an access token and refreshes it when needed. Programs that use the same folder take turns, so a refresh token is never used twice, which would end the sign-in.

Guide: [`docs/guides/native-sign-in.md`](../../docs/guides/native-sign-in.md). Spec: [`specs/054-native-sign-in`](../../specs/054-native-sign-in/spec.md).

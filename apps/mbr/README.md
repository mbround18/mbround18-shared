# mbr

Generate a Rust project already wired to the `mbr-*` crates, keep it in step with the templates,
and check that the machine's toolchain is still supported.

```sh
cargo install --locked --git https://github.com/mbround18/mbround18-shared --tag v0.3.0 mbr
mbr doctor
mbr new roanoke --kind service --with postgres,nats,auth,k8s
```

Every subcommand is also an MCP tool: `mbr mcp install` registers it with Claude, Gemini or
Copilot. See [docs/guides/generator.md](../../docs/guides/generator.md).

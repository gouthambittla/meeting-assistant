# Meeting Assistant

An open-source, personal Windows desktop app that gives a developer Claude as a
meeting assistant: your meetings, a brief before each one, a report after,
memory for recurring meetings, and actions through tools like Jira and GitHub.
One user, one laptop. All data stays local in an encrypted database, and
secrets live in Windows Credential Manager.

## Prerequisites

- Windows 10/11
- Rust stable (MSVC toolchain) and Visual Studio Build Tools with the C++ workload
- Node 22 and pnpm
- Strawberry Perl (needed to build the vendored OpenSSL for SQLCipher)
- gitleaks (run before every push)

The repo path may contain a space. If the OpenSSL build fails, set
`CARGO_TARGET_DIR` to a path without spaces.

## Develop

```
pnpm install
pnpm tauri dev      # run the app
pnpm test           # frontend tests
pnpm lint
pnpm typecheck
cd src-tauri && cargo test
```

## License

MIT

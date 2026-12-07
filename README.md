# Meeting Assistant

An open-source, personal Windows desktop app that gives a developer Claude as a
meeting assistant: your meetings, a brief before each one, a report after,
memory for recurring meetings, and actions through tools like Jira and GitHub.
One user, one laptop. All data stays local in an encrypted database, and
secrets live in Windows Credential Manager. No backend server, no telemetry.

## Features (week 1)

- Home with a greeting, "Next up", Today and Next 7 days. Without a Microsoft
  client ID the app uses a sample calendar and shows a "Sample data" badge.
- Microsoft sign-in (OAuth code + PKCE in the system browser) and Microsoft
  Graph calendar sync, every 5 minutes and on demand.
- Reminders as Windows toasts with Join and Open buttons (default 10 minutes
  before, 0-60 in Settings). Join opens Teams, or the browser as a fallback.
- Tray residency: closing the window keeps reminders working. Single instance,
  optional start with Windows.
- Ctrl K command bar: search meetings, go to a page, join the next meeting,
  refresh, toggle theme.
- Settings: Anthropic API key (stored in Credential Manager, the UI only sees
  "saved or not"), Test Claude, Microsoft client ID and tenant, reminder
  minutes, theme (system, dark, light), start with Windows, Send test reminder.
- Dark and light themes, with Geist and Geist Mono bundled (no network fonts).

Known week 1 limitations:

- After sign-in only "Signed in" is shown, not the Microsoft account name.
- The rate-limit message has no countdown.

## Build

Prerequisites:

- Windows 10/11
- Rust stable (MSVC toolchain) and Visual Studio Build Tools with the C++ workload
- Node 22 and pnpm
- Strawberry Perl (needed to build the vendored OpenSSL for SQLCipher)
- gitleaks (run before every push)

Run cargo and `pnpm tauri` from PowerShell, not Git Bash: the MSYS perl that
Git Bash puts first on PATH breaks the vendored OpenSSL build
("Can't locate Locale/Maketext/Simple.pm"). The first build compiles OpenSSL
and takes a while; later builds use the cache.

The repo path may contain a space. If the OpenSSL build fails because of it,
set `CARGO_TARGET_DIR` to a path without spaces, for example
`D:\ma-target` (user environment variable).

```
pnpm install
pnpm tauri dev      # run the app (toast buttons need the installed build)
pnpm tauri build    # NSIS installer
pnpm test           # frontend tests
pnpm lint
pnpm typecheck
cd src-tauri
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

`src/lib/ipc/bindings.ts` is generated when `cargo test` runs. Do not edit it.

## Register your own Microsoft Entra app

Real calendar data needs your own app registration. Without one the app keeps
using the sample calendar.

1. In the Microsoft Entra admin center, go to App registrations and choose New registration.
2. Supported account types: single tenant or multi-tenant, as suits your account.
3. Under Authentication, add a platform "Mobile and desktop applications" with
   the redirect URI `http://localhost`, and make sure the app is allowed as a
   public client (no client secret is used).
4. Under API permissions, add the delegated Microsoft Graph permissions
   `User.Read`, `Calendars.Read`, `offline_access`, `openid` and `profile`.
5. Copy the Application (client) ID, for example
   `00000000-0000-0000-0000-000000000000`.
6. In the app, open Settings, paste the client ID and the tenant (your tenant
   ID or domain such as `contoso.com`, or `organizations` for any work account),
   then choose Sign in.

## Manual acceptance

Run on the installed NSIS build (`pnpm tauri build`, then the installer in
`src-tauri/target/release/bundle/nsis/`):

1. Fresh install opens Home with "Sample data", greeting, Sprint Planning
   "in 10 min", Today and Next 7 days.
2. Dark, light and system themes match the canvas colors; fonts are Geist and
   Geist Mono with the network disconnected.
3. Ctrl K: search, go to page, join next, refresh and toggle theme all work by
   keyboard only.
4. Save an API key: the footer shows "claude ready"; Test Claude shows
   Connected (real key, manual only). The key is visible in Credential Manager
   under `com.meetingassistant.desktop` and absent from `%APPDATA%` files
   (search for the key prefix).
5. Within 10 minutes of a meeting start (or via Send test reminder) a toast
   appears with Join and Open; both work; closing the window keeps reminders
   working.
6. Delete the `db_key` credential and restart: "Local data can't be unlocked"
   appears and Reset works.
7. With a real client ID: Sign in, real meetings replace sample data, Sign out
   returns to sample.

## License

MIT

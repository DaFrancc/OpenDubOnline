# OpenDubOnline

Dub over video clips with your friends. One person runs the host program; everyone,
the host included, plays in their browser. Each player records their lines on their
own machine, and the host program puts the takes together into the finished dub.

The plan is in [`DESIGN.md`](DESIGN.md).

## Status

A skeleton: the host program serves the site over HTTPS with its own certificate,
and the page connects back to it and checks the microphone. No game yet.

## Run it

You need Rust (1.88 or later) and Node.js (22 or later).

```sh
cd web
npm install
npm run build
cd ..
cargo run --release
```

Open https://localhost:7878. To let friends in, forward port 7878 on your router and
send them `https://YOUR-PUBLIC-IP:7878`. Their browser warns that the connection is
not private the first time, because the certificate is the host program's own: they
choose **Advanced**, then **Proceed**. Change the port with `--port`.

The certificate is kept in the program's data folder (on Linux
`~/.local/share/opendub/tls`), so friends are not warned again next time.

## Development

`npm run dev` in `web/` serves the site with live reload at http://localhost:5173 and
forwards the game's connection to a host program running on port 7878. The site is
built into the host program, so run `npm run build` before `cargo build` to ship
changes.

```sh
cargo clippy --all-targets   # Rust lints
cd web && npm run check      # TypeScript and Svelte checks
```

## Layout of the repository

| Path | What |
|---|---|
| `crates/host` | `opendub`, the host program |
| `web/` | The site every player uses (TypeScript, Svelte, Vite) |

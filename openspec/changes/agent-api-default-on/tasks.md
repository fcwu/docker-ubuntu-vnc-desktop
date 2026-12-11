## 1. Default

- [x] 1.1 Test: with no `AGENT_API` the config has the agent API on, and `AGENT_API=false` turns it off; the open-web warning without settings names `WEB_PASSWORD`
- [x] 1.2 `vncd/src/config.rs`: default `agent_api` to true; fix the tests and doc comments that assumed off
- [x] 1.3 Run `cargo test` and `cargo clippy` in `vncd`

## 2. Docs

- [x] 2.1 README.md and README.zh-TW.md: `AGENT_API` default `true`, drop `-e AGENT_API=true` from examples, say how to turn it off
- [x] 2.2 Shorten the Features list to one line per item
- [x] 2.3 Shorten the Passwords section
- [x] 2.4 ARCHITECTURE.md: agent paths are on unless `AGENT_API=false`

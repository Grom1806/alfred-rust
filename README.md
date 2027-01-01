<p align="center">
  <img src="assets/hero.svg" alt="Alfred — Local-first desktop intelligence" width="100%" />
</p>

<p align="center">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-3cc5a1?style=flat-square" /></a>
  <img alt="Rust 1.100+" src="https://img.shields.io/badge/Rust-1.100%2B-b86b43?style=flat-square" />
  <img alt="Windows first" src="https://img.shields.io/badge/platform-Windows%20first-326a9d?style=flat-square" />
  <img alt="Developer preview" src="https://img.shields.io/badge/status-developer%20preview-d1a852?style=flat-square" />
</p>
<p align="center"><a href="#quick-start">Quick start</a> · <a href="#architecture">Architecture</a> · <a href="#safety--privacy">Safety</a> · <a href="README.ru.md">Русский</a></p>

## Your computer. Your assistant.

**Alfred** is an experimental, Windows-first desktop assistant written in Rust. It brings understanding, planning, desktop interaction, application knowledge, speech and result verification into one modular system. Rather than sending every instruction to a large language model, Alfred is designed to try structured commands and learned procedures first, using a model when the task needs reasoning.

> The goal: an assistant that knows how to complete a task, can explain what happened, and does not confuse intention with a verified result.

This repository is a source-only developer preview. The default CLI simulates desktop actions; real desktop control is opt-in. It is not a production-ready autonomous agent or a claim of superiority over other assistants.

## What makes Alfred different?

| Capability | Approach |
| :-- | :-- |
| ⚡ **Fast local path** | Recognize supported commands in code and reuse known plans instead of always calling a model. |
| 🧠 **Model orchestration** | Separate reasoning from execution; adapters for Claude, Codex, OpenAI-compatible endpoints and Anthropic API are present in the source. |
| 📚 **Application knowledge** | Discover application controls and resources; build and reuse maps, lessons and procedures. |
| 👁 **Multiple observation methods** | Structured interface data, OCR and screen pixels are distinct sensing layers. |
| 🛠 **Native desktop actions** | Windows-oriented tools for windows, files, browser, office workflows, drawing and system inspection. |
| 🛡 **Policy and verification** | Permission rules, confirmation paths, post-action checks and event journaling are separate from planning. |
| 🎙 **Voice architecture** | Speech recognition, synthesis and a voice loop are separate crates; real voice setup needs additional components and credentials. |

Experimental components vary in maturity. No live Windows, voice, cloud-model or head-to-head performance claims are made here.

## Quick start

Install [Rust](https://rustup.rs/) 1.100 or later. Run inside the repository root:

```bash
cargo build --locked -p alfred-cli
cargo run --locked -p alfred-cli -- --help
cargo run --locked -p alfred-cli -- --events
```

In the text console try `открой Блокнот` (open Notepad). The default simulated desktop lets you explore supported commands without opening a real Windows application.

### Run the checks

```bash
cargo run --locked -p alfred-cli -- --selftest
cargo test --locked --workspace
```

**Release validation (Linux x86-64, Rust 1.100.1):** CLI build succeeded; 35/35 smoke checks passed. The workspace run passed 3,647 tests, with 15 ignored and one fixture-permission failure. After restoring executable permissions, that exact test passed on rerun (3,648 passing tests total across both runs). Real Windows desktop and voice are not validated by these results.

The `--real` flag enables real Windows desktop operations. Use a disposable test environment, review the permission model and enable only the integrations you intend to use. Optional models and third-party services may require separate accounts, installation or payment. Do not copy a personal configuration or real credentials into this repository.

## Architecture

```mermaid
flowchart LR
    A[Voice or text] --> B[Intent & policy]
    B --> C{Known procedure?}
    C -->|Yes| D[Native / learned plan]
    C -->|No| E[Model adapter]
    E --> D
    D --> F[Executor / confirmation]
    F --> G[Desktop & tools]
    G --> H[Result verification]
    H --> I[Reply & event journal]
    H --> J[Knowledge / lessons]
    J --> C
```

The workspace separates shared types, intent and planning, model adapters, sensing, knowledge, execution tools, turn processing, voice, and application entry points. Dependencies follow the direction of the numbered layers.

| Layer | Responsibility |
| :-- | :-- |
| `0-base` | Types, desktop abstractions, environment and fuzzy matching |
| `1-understand` | Intent, planning and permission policy |
| `2-brain` | Model adapters and routing |
| `3-senses` | Screen observation, OCR and live views |
| `4-knowledge` | App maps, memory, lessons, methods and plan cache |
| `5-hands` | Files, web, Windows, office and other execution tools |
| `6-core` | Executor, turn lifecycle, journaling and tasks |
| `7-voice` | Audio input, speech synthesis and voice records |
| `8-app` | CLI, voice loop, UI and Telegram bridge |

See [the architecture notes](docs/ARCHITECTURE.md) and [the execution ladder](docs/LADDER.md) for the existing design. Some developer notes describe experimental or planned work rather than shipped features.

## Safety & privacy

- Start in simulation; real desktop access requires explicit opt-in.
- Treat files, screen content and web pages as untrusted input. Inspect confirmations and verify consequential effects.
- Keep credentials, private configuration, voice samples, screenshots, logs and personal datasets outside the repository. Use your own trusted credential store.
- Do not use Alfred on another person's computer, account or data without permission.

See [SECURITY.md](SECURITY.md) for reporting security issues.

## Contributing

We welcome reproducible bug reports, small well-tested improvements and documentation from new contributors. Describe the OS, affected crate and expected vs observed behaviour. Prefer the simulated desktop and synthetic fixtures for tests. See [CONTRIBUTING.md](CONTRIBUTING.md) and [coding rules](docs/CODING-RULES.md).

## The next frontier: Alfred OS & Workshop

Alfred is being developed with a longer-term ambition: an assistant that can grow its own capabilities instead of remaining a fixed collection of commands.

### Alfred OS

A dedicated operating-system experience built around Alfred. The vision is to make the assistant a first-class part of the system, with native access to applications, files, services and devices through explicit permission boundaries. A local-first architecture would let routine tasks work independently of cloud AI, while stronger models could be connected when necessary. The first step is to explore a lightweight system foundation and a dedicated Alfred shell; a standalone kernel is not a commitment at this stage.

### Alfred Workshop

An extensibility layer intended to turn compatible open-source projects into Alfred tools. Instead of manually coding every integration, the proposed pipeline is:

```mermaid
flowchart LR
    R[GitHub repository] --> S[Inspect source and license]
    S --> B[Build and test in isolation]
    B --> A[Generate tool adapter]
    A --> V[Verify capabilities and permissions]
    V --> T[Register as Alfred tool]
```

For example, a compatible PDF utility or image-processing project could become a new capability that Alfred invokes through a stable interface. Workshop would inspect dependencies, respect licenses, run builds and tests in an isolated environment, define inputs and outputs, and register only verified tools with explicit permissions. Private repositories would require authorized access. Compatibility depends on the project; arbitrary repositories are not assumed safe or immediately usable.

Both Alfred OS and Workshop are **roadmap concepts**, not released functionality. Their goal is to make Alfred progressively more capable while preserving local control, auditability and reliable execution.

## Roadmap

- [ ] Alfred OS: dedicated assistant-first operating environment
- [ ] Alfred Workshop: verified tool integrations from compatible repositories
- [ ] Reproducible, clean Windows installation and real-device validation
- [ ] Verified learning across unseen tasks and after restart
- [ ] Public, reproducible comparison benchmarks (correctness, latency, model calls)
- [ ] Stable extension and integration documentation
- [ ] Accessible, opt-in voice and desktop experiences

## License

Alfred's original source in this repository is available under the [MIT License](LICENSE). Third-party assets and dependencies retain their own licenses; see [notices](THIRD_PARTY_NOTICES.txt) and the [Golos font license](crates/8-app/alfred-panes/assets/golos-OFL.txt). No private history, recordings, benchmark screenshots or original personal configuration are part of this source-only release.

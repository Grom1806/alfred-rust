# Contributing to Alfred

1. Describe the issue or feature and the affected layer.
2. Use a fork and a focused change. Follow the [architecture](docs/ARCHITECTURE.md) and [coding rules](docs/CODING-RULES.md).
3. Run `cargo fmt --all -- --check` and relevant tests; prefer synthetic fixtures over personal data. Never commit credentials, recordings, screen captures containing private data or actual logs.
4. Check the user-facing result, not only tool invocation. Describe what was and was not tested, especially Windows-native operations and model usage.
5. Open a pull request with reproduction steps, expected behavior, test results and a short explanation of the trade-offs.

Contributions to the original Alfred code are offered under the project's MIT license. Keep third-party copyright and license notices intact. Do not publish private or proprietary material.

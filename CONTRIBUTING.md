# Contributing to flutter_housekeeper

Thank you for your interest in contributing to `flutter_housekeeper`!

## Development Setup

1. Ensure you have Rust 1.85 or later installed (`rustup update`).
2. Clone the repository:
   ```bash
   git clone https://github.com/Guldem/flutter_housekeeper.git
   cd flutter_housekeeper
   ```
3. Run tests:
   ```bash
   cargo test
   ```

## Code Quality & Verification

Before submitting a pull request, ensure all checks pass:

```bash
# 1. Format check
cargo fmt --check

# 2. Lint check
cargo clippy --all-targets -- -D warnings

# 3. Test suite (including integration tests)
cargo test

# 4. Release build check
cargo build --release --locked
```

## Pull Request Guidelines

- Keep changes focused and well-scoped.
- Add unit or integration tests for new functionality or bug fixes.
- Update `CHANGELOG.md` under an `[Unreleased]` section if introducing noticeable features or fixes.
- Follow existing code style and formatting standards.

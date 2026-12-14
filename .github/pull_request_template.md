## Summary

<!-- Describe what changed and why. Link any related issue with "Closes #123". -->

## Type of Change

- [ ] Bug fix
- [ ] New feature
- [ ] Refactor / cleanup
- [ ] CI / tooling

## Affected Areas

- [ ] `smf-vdf`
- [ ] `smf-core`
- [ ] `smf-cli`
- [ ] `smf-gui`
- [ ] `.github`

## Verification

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo build --bin smf --bin smf-gui`

## Safety & Policy Checks

- [ ] No real Steam `.vdf` files or cache dumps are committed.
- [ ] No `.local-docs/` files or temporary artifacts are committed.
- [ ] Lossless VDF round trips, atomic writes, and backup guarantees are preserved where applicable.
- [ ] This contribution is compatible with `GPL-3.0-or-later`.

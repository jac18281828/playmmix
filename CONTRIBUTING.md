# Contributing to `playmmix`

Bug reports, fixes and features are all welcome.

## Make a pull request

1. Fork the repo and branch from `main`.
2. Add tests for anything that changes behavior.
3. Update the docs when you change what they describe.
4. Make the checks below pass.
5. Open the pull request.

Every commit in this repo is required to maintain linear history. Always rebase
your change, or we will rebase and force push it before merging. If the rebase
causes a merge conflict, it may block your change.

## Run the checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

GitHub runs these and a few more on your pull request.

## Test your change

Check that each new test fails when you break the code it covers. Tests must
not use the network, the clock or files outside the repo.

Keep logic that needs no browser API in plain functions, so `cargo test` can
cover it. If you change the layout, check it in a browser at desktop and phone
widths against `docs/layout-spec.md`.

## Write your commits

Use [Conventional Commits](https://www.conventionalcommits.org), such as
`fix(control): …`.

Please sign your commits. If you can't, say so in the pull request and the
maintainer will sign them for you; you stay their author.

## Match the style

Match the file you are in. Keep functions small, and choose names for what they
mean, without type or namespace affixes. Return `Result` or `Option` rather
than calling `unwrap` outside tests. Keep modules under about 1,500 lines of
non-test code.

Ask in an issue before adding a dependency. It must build for
`wasm32-unknown-unknown`.

## Report a bug

Open an issue that says what you did, what you expected and what you got. If a
program assembles or runs wrong, click **Share** and paste the link into the
issue.

## Use an AI agent

Point your agent at `AGENTS.md`, which holds the conventions and checks it must
follow.

## License

`playmmix` is distributed under the BSD 3-Clause License (`LICENSE.md`). By
contributing you agree that your contributions are licensed under the same
terms.

# Contributing

The project lives on GitHub at
[JoshClose/ravendb-rust-client](https://github.com/JoshClose/ravendb-rust-client). Issues
and pull requests are welcome there.

- [PLAN.md](https://github.com/JoshClose/ravendb-rust-client/blob/HEAD/PLAN.md) describes the
  design, the roadmap, and how the port is kept in sync with upstream RavenDB releases.
- There is one branch per RavenDB line (`v6.2`, `v7.2`). A change that every line needs
  starts on the oldest branch and is merged forward; nothing is merged backward.
- This guide lives in the `book/` folder of each branch. Every page has a "Suggest an edit"
  button that opens it on GitHub. Code samples live in `book/examples` and are compiled and
  tested in CI; `cargo xtask docs check` runs the same checks as CI on the guide.

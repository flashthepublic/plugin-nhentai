Build the release wasm first, and not in parallel with the tests, which load it: `cargo build --target wasm32-unknown-unknown --release`
Then run the integration tests: `cargo test --test lookup_test -- --nocapture`

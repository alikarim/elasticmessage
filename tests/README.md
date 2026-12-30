# Testing Elastic Message

Run each example from the repository root on macOS or Linux. See [Contributing](../CONTRIBUTING.md#test) for prerequisites. These checks use no live agents. The separate [live experiments](../probes/) can use your model quota.

## Standard suite

Check broker behavior, process recovery, and local interoperability. The `changes` suite also runs the [read-only observer](../skills/elastic-message/scripts/observer.py) with Python 3 against a temporary broker. It checks that a pending question stays pending and that neither the route target nor the message body appears in the output.

```sh
cargo test --locked
cargo test --locked -p em-clock --features test-clock
cargo test --locked -p em --features test-clock --test clock
```

## Conformance

Check whether the tests detect deliberately broken rules. See the [coverage report](coverage/REPORT.md) for results.

```sh
python3 tests/coverage/coverage.py
```

Compare the Rust and JavaScript brokers on 100 generated traces.

```sh
cargo build --locked --release -p em-broker --example trace
python3 tests/behaviour/compare.py random \
  target/release/examples/trace \
  "node tests/behaviour/second/broker.mjs" 0 100
```

## Reliability and performance

Simulate 1,500 sequences of failures and restarts.

```sh
EM_SEEDS=1500 cargo test --locked --release \
  -p em-broker --test simulation
```

Measure performance as history grows to a million messages. Allow extra disk space for this benchmark.

```sh
cargo run --locked --release -p em-broker \
  --example load -- 1000 1000000
```

## Interoperability

Exercise 15 protocols with 200 random messages and seed 7. The Node.js script independently checks the hashes in `report/`. SSH needs the programs of OpenSSH, including `/usr/sbin/sshd`: macOS has them, and on Linux the package is usually `openssh-server`.

```sh
cargo run --locked -p em-interop -- 200 7
node tests/verify/hashes.mjs
```

To include NATS, RabbitMQ, and Kafka, start Docker and run the [18-protocol test](../specs/10-conformance.md).

```sh
tests/brokers.sh up
EM_BROKERS=1 cargo run --locked -p em-interop
tests/brokers.sh down
```

## Official SDK round trips

Use Python 3.12 in a fresh virtual environment. From the repository root run

```sh
python3 -m pip install -r tests/sdk/requirements.txt
cargo test --locked -p em-interop --bin em-interop official_sdk_roundtrips -- --ignored --nocapture
```

The Rust codecs supply the frames and check the returned message hashes. The A2A Python SDK dispatches SendMessage through an in-process HTTP application. The MCP Python SDK runs its client and server over memory streams. The echo handlers are test code. No model, API key or hosted agent is involved. Text samples include control characters, Unicode and both size boundaries. One file sample includes a line range.

The interoperability workflow runs these checks and then exercises all 18 transports and formats with NATS, RabbitMQ and Kafka on loopback. Regenerate the SDK pins with `uv pip compile --python 3.12 --universal --no-header --no-annotate tests/sdk/requirements.in -o tests/sdk/requirements.txt`.

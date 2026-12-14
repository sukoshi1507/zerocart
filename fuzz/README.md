# Fuzzing

Two inputs come from outside: the HTTP requests any device of the network can send to ZeroSend, and the packets of
whatever says it is an MD Dumper. The normal tests feed both with made-up bytes; these targets do it longer, guided
by coverage, on a stable Rust:

```sh
cd fuzz
FLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table -Cllvm-args=-sanitizer-coverage-trace-compares --cfg fuzzing -Cdebug-assertions -Coverflow-checks=on"
RUSTFLAGS="$FLAGS" cargo build --release --target x86_64-unknown-linux-gnu
mkdir -p corpus/read_request corpus/md_packet
./target/x86_64-unknown-linux-gnu/release/read_request -max_total_time=600 corpus/read_request
./target/x86_64-unknown-linux-gnu/release/md_packet -max_total_time=600 corpus/md_packet
```

ifeq (run,$(firstword $(MAKECMDGOALS)))
  ARGS := $(wordlist 2,$(words $(MAKECMDGOALS)),$(MAKECMDGOALS))
  $(eval $(ARGS):;@:)
endif

PYTHON := python3

L_CUBIOMES := $(filter-out ./submodules/cubiomes/tests.c,$(wildcard ./submodules/cubiomes/*.c))
L_SFMT := ./submodules/sfmt/SFMT.c

compile:
	gcc main.c ./filters/*.c ./logic/*.c ./util/*.c $(L_CUBIOMES) $(L_SFMT) -lm -pthread -Ofast -DSFMT_MEXP=19937 -g -mavx -Wno-format -o seed

py:
	$(PYTHON) config.py

pyn:
	$(PYTHON) config.py noname

run:
	./seed $(ARGS)

lavachecker:
	java -jar jar/lava_checker.jar

# Rust port (see README). "make rust-run 4" runs with 4 threads.
ifeq (rust-run,$(firstword $(MAKECMDGOALS)))
  RUST_ARGS := $(wordlist 2,$(words $(MAKECMDGOALS)),$(MAKECMDGOALS))
  $(eval $(RUST_ARGS):;@:)
endif

rust:
	cargo build --release

# Always passes an argument: without any, the program opens its window.
rust-run:
	./target/release/goats --filter data/filter.txt $(RUST_ARGS)

rust-test:
	cargo test --release --features c-oracle

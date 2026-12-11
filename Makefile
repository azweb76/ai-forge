# Build and check everything. `make` builds the forge and forge-runner binaries and installs the Node tools;
# `make check` runs what CI runs.

CARGO ?= cargo
PNPM ?= pnpm
PROFILE ?= release
CARGO_PROFILE := $(if $(filter release,$(PROFILE)),--release,)

.PHONY: all build node test lint fmt fmt-check clippy openapi ts-client swagger-ui deps-age check run clean

all: build

## build: the forge and forge-runner binaries (target/$(PROFILE)/) and the Node tools.
build: node
	$(CARGO) build --workspace --locked $(CARGO_PROFILE)

## node: install the Node tools from pnpm-lock.yaml.
node: node_modules/.modules.yaml

node_modules/.modules.yaml: package.json pnpm-lock.yaml pnpm-workspace.yaml
	$(PNPM) install --frozen-lockfile
	@touch $@

test:
	$(CARGO) test --workspace --locked

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all --check

clippy:
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings

openapi: node
	$(PNPM) run lint:openapi

ts-client: node
	$(PNPM) run check:ts-client

swagger-ui: node
	$(PNPM) run check:swagger-ui

## deps-age: every locked crate was published at least 12 hours ago (pnpm checks npm itself).
deps-age:
	node scripts/check-crate-age.mjs

lint: fmt-check clippy openapi

## check: everything CI runs.
check: lint test ts-client swagger-ui deps-age

## run: forge serve on FORGE_FACTORY (default: the full test fixture).
run: build
	FORGE_FACTORY=$${FORGE_FACTORY:-crates/forge-core/tests/fixtures/valid/full} ./target/$(PROFILE)/forge serve

## clean: remove build output and installed Node tools.
clean:
	$(CARGO) clean
	rm -rf node_modules

# Day-to-day targets. CI runs `make check` and `make test-render` on Linux.
.PHONY: build test test-render test-windows bench lint fmt check layers check-cross downstream doc bump release-checks pre-publish publish clean

# Machine-local settings, kept out of git: DOWNSTREAM below.
-include local.mk

build:
	cargo build

# Offscreen render tests draw on whatever GPU adapter is found (Vulkan, GL,
# or a software one) and skip, saying why, when there is none.
test:
	cargo test --all-features

# The same tests on GL through Mesa's software rasterizer, on a virtual
# display, where a missing adapter fails them instead of skipping. Mesa's
# EGL is named because a GPU vendor's EGL may be picked first and refuse to
# open a device without a window.
MESA_EGL_VENDOR ?= /usr/share/glvnd/egl_vendor.d/50_mesa.json

test-render:
	__EGL_VENDOR_LIBRARY_FILENAMES=$(MESA_EGL_VENDOR) LIBGL_ALWAYS_SOFTWARE=1 \
		WGPU_BACKEND=gl MISTY_REQUIRE_GPU=1 xvfb-run -a cargo test --all-features

# Presses, types, and clicks at a real window on each Linux desktop, in
# containers with a virtual display, and checks what it hears, and what the
# Orca screen reader says of one. DESKTOPS picks
# some of them (`make test-windows DESKTOPS="kde gnome"`). Needs Docker.
DESKTOPS ?= x11 sway kde gnome orca

test-windows:
	tools/dev/test_windows.sh $(DESKTOPS)

# Frame timings of the heaviest views in a release build, on the same
# software GL as test-render so numbers compare across machines.
bench:
	__EGL_VENDOR_LIBRARY_FILENAMES=$(MESA_EGL_VENDOR) LIBGL_ALWAYS_SOFTWARE=1 \
		WGPU_BACKEND=gl xvfb-run -a cargo test --release -p misty --all-features \
		-- --ignored --nocapture --test-threads=1 bench_

lint:
	cargo clippy --all-targets --all-features -- -D warnings

fmt:
	cargo fmt --all

check:
	cargo fmt --all --check
	$(MAKE) lint
	$(MAKE) layers

# Checks every app built on this checkout, so an API change that breaks
# one shows the day it is made. DOWNSTREAM lists their folders, set in
# local.mk; an app with a `.cargo/local.toml` is checked with it, as such
# apps need it to build against the sibling checkout.
DOWNSTREAM ?=

downstream:
	@test -n "$(DOWNSTREAM)" || { echo "set DOWNSTREAM in local.mk to the apps' folders"; exit 2; }
	@failed=; for app in $(DOWNSTREAM); do \
		echo "== $$app"; \
		config=; test -f "$$app/.cargo/local.toml" && config="--config .cargo/local.toml"; \
		(cd "$$app" && cargo check --workspace --all-targets $$config) || failed="$$failed $$app"; \
	done; \
	test -z "$$failed" || { echo "broken:$$failed"; exit 1; }

# The module layering rules of tests/layers.rs: no module
# imports from a layer above its own, only the window layer names winit and
# it imports no other layer, and the base layer imports no GPU, window, or other GUI
# crate.
layers:
	cargo test -p misty --test layers

# Type-checks the workspace, tests and examples included, for Windows and
# macOS. Each target must be installed for the toolchain used (`rustup
# target add`); TOOLCHAIN picks another one, such as `TOOLCHAIN=+nightly`.
# Built under target/cross so the host build is kept.
CROSS_TARGETS ?= x86_64-pc-windows-gnu aarch64-apple-darwin
TOOLCHAIN ?=

# Apple targets check every feature but `notify`: its macOS backend builds
# Objective-C in a build script, which needs Apple's own compiler.
APPLE_FEATURES := dialogs,global-hotkey,kdl,locale,pdf,print,single-instance,testing,tray

check-cross:
	for target in $(CROSS_TARGETS); do \
		case $$target in \
			*-apple-*) features="--features $(APPLE_FEATURES)" ;; \
			*) features="--all-features" ;; \
		esac; \
		cargo $(TOOLCHAIN) check --all-targets $$features \
			--target $$target --target-dir target/cross || exit 1; \
	done

# Every feature, as docs.rs builds it (`[package.metadata.docs.rs]`).
doc:
	RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features

# The version being released, read from Cargo.toml.
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

# Moves VERSION to the next one: the patch by default, or the minor or
# major part (`make bump PART=minor`). `cargo set-version`, from cargo-edit
# (`cargo install cargo-edit`), writes it to Cargo.toml and Cargo.lock.
# The CHANGELOG section for it is yours to write, which release-checks
# asks for. Nothing is committed.
PART ?= patch

bump:
	@cargo set-version --help >/dev/null 2>&1 || \
		{ echo "bump: install cargo-edit first: cargo install cargo-edit"; exit 1; }
	@cargo set-version --bump $(PART)
	@new=$$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1); \
	echo "bump: $(VERSION) -> $$new; add a '## [$$new]' section to CHANGELOG.md, commit, then make publish"

# What both pre-publish and publish check first: a clean tree, a CHANGELOG
# section for VERSION, no tag for it yet, the checks, the tests (render
# tests included, failing without an adapter), the Windows and macOS
# builds, and the docs as docs.rs builds them.
release-checks:
	@test -z "$$(git status --porcelain)" || \
		{ echo "release: commit or stash the changes first"; exit 1; }
	@grep -q '^## \[$(VERSION)\]' CHANGELOG.md || \
		{ echo "release: add a '## [$(VERSION)]' section to CHANGELOG.md"; exit 1; }
	@! git rev-parse -q --verify "refs/tags/v$(VERSION)" >/dev/null || \
		{ echo "release: tag v$(VERSION) exists; run make bump first"; exit 1; }
	$(MAKE) check
	$(MAKE) test-render
	$(MAKE) check-cross
	$(MAKE) doc

# Everything a release must pass, without uploading: the release checks,
# the files the package holds, and a dry-run publish of it.
pre-publish: release-checks
	cargo package --list
	cargo publish --dry-run

# Uploads VERSION to crates.io once the release checks pass and you confirm,
# then tags the commit and pushes the tag. No dry run first: `cargo publish`
# packages and builds the crate before it uploads. A published version
# cannot be replaced, only yanked.
publish: release-checks
	@printf 'Publish misty %s to crates.io and push tag v%s? [y/N] ' \
		"$(VERSION)" "$(VERSION)"; \
		read answer; \
		case "$$answer" in \
			[yY]|[yY][eE][sS]) ;; \
			*) echo "publish: cancelled"; exit 1 ;; \
		esac
	@cargo publish
	@git tag -a "v$(VERSION)" -m "misty $(VERSION)"
	@git push origin "v$(VERSION)"

clean:
	cargo clean

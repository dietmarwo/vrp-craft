# Releasing

A release of vrp-craft is a tag on `main` with a GitHub release. Publishing the GitHub release also uploads the Python package `vrp-craft` to PyPI. The Cargo package `ails-rust` is not published on crates.io; it is used as a Git dependency.

## Version and tag

- The tag is `v` followed by the `version` in `Cargo.toml`, for example `v0.1.0`.
- The Python package takes its version from `bindings/python/Cargo.toml`. Keep it equal to the solver's version, and update `bindings/python/Cargo.lock` with it. The install commands in the README, `python/README.md` and `docs/python-api.md` name the tag; a test checks the one in `docs/python-api.md`.
- A release that changes no solver source keeps the version only if no tag for it exists yet. Otherwise raise the version.
- **Raising the version changes `Cargo.toml` and `Cargo.lock`.** `evidence/repair8/build.json` pins both, together with `build.rs`, `src/` and the frozen candidates. After a version change that record no longer matches the tree. Update the table of frozen records in the README and in `scripts/README.md` in the same change. If the solver source changed as well, the recorded timings describe the previous revision and a new timed study is needed before they are quoted for the new one.

## Steps

1. **Check the tree.** On Linux with Rust, JDK 21, Python 3.10+, C and C++ compilers, GNU `patch`, `sha256sum` and `taskset`:

   ```sh
   cargo fmt --all -- --check
   cargo test --locked --all-features --all-targets -- --test-threads=1
   cargo test --locked --features repair-candidate --all-targets -- --test-threads=1
   bash scripts/qualify.sh
   python3 -m unittest discover -s benchmarks/repair8 -p 'test_*.py'
   python3 -m unittest discover -s benchmarks/packing -p 'test_*.py'
   bash scripts/qualify-python.sh
   ```

   The last script needs network access for pip and Cargo.

   With a serial reference built from the stage 0–7 revision, also run `bash scripts/qualify-parallel8.sh PATH-TO-REFERENCE`. See the [qualification notes](scripts/README.md).

2. **Write the changelog entry.** Add a dated section for the version to `CHANGELOG.md`, with the link to its release at the bottom.

3. **Regenerate the checksums.**

   ```sh
   bash scripts/update-checksums.sh
   sha256sum --quiet -c SHA256SUMS
   ```

4. **Merge to `main`.**

5. **Create the GitHub release.** The pull request has already run `.github/workflows/python-package.yml`, which builds the Linux wheels and the source distribution and tests the wheel. Check that it passed. On the repository's releases page, draft a new release, choose "Create new tag on publish" with the tag `vX.Y.Z` and the target `main`, and use the changelog entry as the description. The raw evidence archives of the timed studies can be attached as release assets.

6. **Verify the tag.**

   ```sh
   git clone --depth 1 --branch vX.Y.Z https://github.com/dietmarwo/vrp-craft vrp-craft-release
   cd vrp-craft-release
   sha256sum --quiet -c SHA256SUMS
   cargo build --locked --release
   target/release/ails-rust solve vendor/ails-java/data/E-n22-k4.vrp \
     --selector en --exact-routes 4 --seed 41 --iterations 30 > routes.txt
   target/release/ails-rust check vendor/ails-java/data/E-n22-k4.vrp routes.txt --exact-routes 4
   ```

   The last command prints `verified cost=375 vehicles=4`. Then install the Python package from the tag into a fresh virtual environment and solve the same instance:

   ```sh
   python3 -m venv /tmp/vrp-craft-release && /tmp/vrp-craft-release/bin/python -m pip install \
     "git+https://github.com/dietmarwo/vrp-craft@vX.Y.Z"
   /tmp/vrp-craft-release/bin/python -c "import vrp_craft as v; i = v.Instance.from_file('vendor/ails-java/data/E-n22-k4.vrp'); print(v.__version__, v.solve(i, exact_routes=4, selector='en', seed=41, iterations=30).cost)"
   ```

   It prints the version and `375`.

7. **Check PyPI.** Publishing the release starts the `publish` job of `python-package.yml`, which uploads the wheels and the source distribution through trusted publishing. Then:

   ```sh
   python3 -m venv /tmp/vrp-craft-pypi && /tmp/vrp-craft-pypi/bin/python -m pip install "vrp-craft[master]==X.Y.Z"
   /tmp/vrp-craft-pypi/bin/python -c "import vrp_craft; print(vrp_craft.__version__)"
   ```

## PyPI setup, once

Trusted publishing needs no token in the repository.

1. On pypi.org, under Account settings, Publishing, add a pending publisher: project `vrp-craft`, owner `dietmarwo`, repository `vrp-craft`, workflow `python-package.yml`, environment `pypi`.
2. On GitHub, under Settings, Environments, create the environment `pypi`. Optionally require a reviewer, so that every upload waits for approval.

The first published release creates the project on PyPI. A version cannot be uploaded twice; a failed upload needs a new version.

## Using a release

```toml
[dependencies]
ails-rust = { git = "https://github.com/dietmarwo/vrp-craft", tag = "v0.3.0" }
```

Add `features = ["repair-candidate"]` for the faster repair scan.

```sh
python -m pip install vrp-craft
```

## Not covered

- **crates.io.** The package is not published. Publishing would need a license and a repository field in `Cargo.toml`, and a decision about the package name. Both change a pinned file.
- **Python wheels for macOS and Windows.** Only Linux wheels are built. The build script calls `sha256sum`, which macOS and Windows lack by default.
- **Binaries.** No prebuilt executables are attached. `evidence/operational/deployment/` holds the binary of the stage 0–7 study only.
- **Continuous integration.** Only the Python package is built and tested automatically. The checks in step 1 are run by hand.

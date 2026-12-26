# Source this to use the project's own Rust toolchain:  . ./env.sh
root="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -W)"
export RUSTUP_HOME="$root/.toolchain/rustup" CARGO_HOME="$root/.toolchain/cargo"
unix_root="$(cygpath -u "$root")"
export PATH="$unix_root/.toolchain/cargo/bin:$unix_root/.toolchain/llvm-mingw/bin:$PATH"
export PYTHONUTF8=1

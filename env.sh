# Source this in Git Bash to build with the no-Visual-Studio toolchain (see README).
LLVM_MINGW=$(ls -d "$(cygpath -u "$LOCALAPPDATA")"/Microsoft/WinGet/Packages/MartinStorsjo.LLVM-MinGW.UCRT_*/llvm-mingw-*/bin | tail -1)
export PATH="$HOME/.cargo/bin:$LLVM_MINGW:$PATH"
export RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-stable-x86_64-pc-windows-gnullvm}

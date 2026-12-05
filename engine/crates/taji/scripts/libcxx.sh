# Sourced from the repo root, never run. Sets V8_SRC and LIBCXX, the flags that compile a C++ crate against the
# libc++ inside taji-script's prebuilt V8.
#
# That V8 carries Chromium's libc++ (std::__Cr, with libc++abi off Windows) and libc++'s unversioned std:: symbols
# with it (std::runtime_error, std::exception_ptr, std::rethrow_exception). A second C++ library in the same link
# defines those again: zig's static libc++ on the Linux cross-build, and on every MSVC build, cross or native, the
# MSVC STL, whose <exception> defines exception_ptr inline in each object (LNK2005 against V8's exception.obj,
# rusty_v8#1254). So there duckdb-sys, the one other C++ crate, compiles with clang against V8's libc++ headers with
# Chromium's defines (build/config/c++/BUILD.gn) and links no C++ library of its own. A native Mac or Linux build
# links its libc++ or libstdc++ as a shared library, whose copies a static definition wins over.
# The registry names the crate's directory v8-<version>; a Windows path comes out with forward slashes.
V8_SRC=$(cargo metadata --format-version 1 --locked | tr ',' '\n' |
    sed -n 's|\\\\|/|g; s|^"manifest_path":"\(.*/v8-[0-9.]*\)/Cargo.toml"$|\1|p')
[[ -d $V8_SRC/third_party/libc++ ]] || { echo "libcxx.sh: V8's libc++ is not under '$V8_SRC'" >&2; return 1; }
LIBCXX="-I$V8_SRC/buildtools/third_party/libc++ -I$V8_SRC/third_party/libc++/src/include -D_LIBCPP_DISABLE_VISIBILITY_ANNOTATIONS"
LIBCXX+=" -D_LIBCPP_INSTRUMENTED_WITH_ASAN=0 -D_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_EXTENSIVE"
# A Windows host's own cargo builds: cc reads these for the MSVC target, and clang-cl (21 or later) is on PATH.
case $(uname -s) in
    MINGW* | MSYS*)
        export CXX_x86_64_pc_windows_msvc=clang-cl
        export CXXFLAGS_x86_64_pc_windows_msvc="$LIBCXX"
        ;;
esac

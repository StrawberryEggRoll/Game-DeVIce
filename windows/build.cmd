@echo off
setlocal
pushd "%~dp0.." || exit /b 1
rem Use Cargo on PATH, or set GAME_DEVICE_RUST to a directory containing
rem the rustup and cargo homes. RUSTUP_TOOLCHAIN overrides the default.
if not defined RUSTUP_TOOLCHAIN set "RUSTUP_TOOLCHAIN=1.98.1-x86_64-pc-windows-msvc"
if not defined GAME_DEVICE_RUST goto :compiler
set "RUSTUP_HOME=%GAME_DEVICE_RUST%\rustup"
set "CARGO_HOME=%GAME_DEVICE_RUST%\cargo"
set "PATH=%RUSTUP_HOME%\toolchains\%RUSTUP_TOOLCHAIN%\bin;%CARGO_HOME%\bin;%PATH%"
:compiler
if defined LLVM_MINGW if exist "%LLVM_MINGW%\bin\x86_64-w64-mingw32-clang.exe" goto :msvc
echo Set LLVM_MINGW to the root of an LLVM-MinGW UCRT distribution. 1>&2
goto :fail
:msvc
if /I "%VSCMD_ARG_TGT_ARCH%"=="x64" goto :cargo
for /f "usebackq tokens=*" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VCROOT=%%i"
if not defined VCROOT (
    echo Install Visual Studio C++ build tools or use an x64 developer prompt. 1>&2
    goto :fail
)
call "%VCROOT%\VC\Auxiliary\Build\vcvars64.bat" >nul || goto :fail
:cargo
if "%~1"=="" (
    rem Only the Windows bridge needs a static library. Keep the PengVIn cdylib as the Cargo default.
    cargo rustc --lib --crate-type staticlib --release --offline --locked
) else (
    cargo %*
)
set "result=%ERRORLEVEL%"
popd
exit /b %result%
:fail
popd
exit /b 1

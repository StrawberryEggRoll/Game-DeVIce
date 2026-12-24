@echo off
setlocal EnableExtensions DisableDelayedExpansion
pushd "%~dp0..\.." || exit /b 1
set "CSC_EXE=%SystemRoot%\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
set "SETUP_DIR=windows\installer"
set "PACKAGE=dist\Game-DeVIce-0.5.1-r11.1-VODKA-LMB.zip"
set "TEST_EXE=target\InstallerTests.exe"

if not exist "%CSC_EXE%" (
    echo The 64-bit Microsoft .NET Framework C# compiler was not found. 1>&2
    goto :fail
)
if not exist "%PACKAGE%" (
    echo Build the mod package first. Missing "%PACKAGE%". 1>&2
    goto :fail
)
if not exist target\ mkdir target
if not exist target\ goto :fail

rem Optional inputs are read only. Point GAME_DEVICE_TEST_SCREEN to the stock
rem standard .zdr, and GAME_DEVICE_TEST_VFS to an approved VISE loader binary.
rem GAME_DEVICE_TEST_GAME optionally points to your installed game folder. File access is read-only.
rem No GUI, scripts, plugin entry points or launcher binaries are executed.
"%CSC_EXE%" /nologo /noconfig /langversion:5 /codepage:65001 /target:exe /platform:x64 ^
    /optimize+ /debug- /warn:4 /main:GameDeviceSetup.InstallerTests /out:"%TEST_EXE%" ^
    /reference:System.dll,System.Core.dll,System.Runtime.Serialization.dll,System.Xml.dll,System.IO.Compression.dll ^
    /resource:"%PACKAGE%",Package.zip ^
    "%SETUP_DIR%\ScreenMesh.cs" "%SETUP_DIR%\GameArchive.cs" "%SETUP_DIR%\GamePaths.cs" "%SETUP_DIR%\Installer.cs" "%SETUP_DIR%\InstallerTests.cs"
if errorlevel 1 goto :fail
"%TEST_EXE%"
if errorlevel 1 goto :fail
popd
exit /b 0

:fail
popd
exit /b 1

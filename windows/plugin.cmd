@echo off
setlocal
pushd "%~dp0.." || exit /b 1
if /I "%VSCMD_ARG_TGT_ARCH%"=="x64" goto :compile
for /f "usebackq tokens=*" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VCROOT=%%i"
if not defined VCROOT goto :fail
call "%VCROOT%\VC\Auxiliary\Build\vcvars64.bat" >nul || goto :fail
:compile
call windows\build.cmd || goto :fail
set "FLAGS=/nologo /O2 /MD /std:c++17 /EHsc /utf-8 /W4 /Iwindows\sdk"
set "LIBS=target\release\game_device.lib user32.lib winmm.lib xinput9_1_0.lib kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib bcrypt.lib advapi32.lib shlwapi.lib shell32.lib"
cl %FLAGS% /c windows\bridge.cpp windows\world.cpp /Fotarget\ || goto :fail
link /nologo /dll /incremental:no /opt:ref /opt:icf /out:target\GameDevice.asi /implib:target\GameDevice.lib target\bridge.obj target\world.obj %LIBS% || goto :fail
if /I not "%~1"=="test" goto :done
call windows\build.cmd test --release --offline --locked -- --test-threads=1 || goto :fail
cl %FLAGS% windows\bridge_test.cpp /Fotarget\bridge_test.obj /Fetarget\bridge_test.exe user32.lib || goto :fail
target\bridge_test.exe || goto :fail
cl %FLAGS% /WX windows\streamed_test.cpp /Fotarget\streamed_test.obj /Fetarget\streamed_test.exe bcrypt.lib || goto :fail
target\streamed_test.exe || goto :fail
if not exist target\smoke\plugins mkdir target\smoke\plugins
cl %FLAGS% /DGD_TEST_PROVIDER /LD windows\asi_test.cpp /Fotarget\smoke\vise_core.obj /link /out:target\smoke\vise_core.dll /implib:target\smoke\vise_core.lib || goto :fail
cl %FLAGS% windows\asi_test.cpp /Fotarget\smoke\asi_test.obj /Fetarget\smoke\asi_test.exe || goto :fail
copy /y target\GameDevice.asi target\smoke\plugins\GameDevice.asi >nul || goto :fail
target\smoke\asi_test.exe || goto :fail
rem Optional external homebrew fixtures from Digamma-PC's test build.
if not defined DG_CORE_TESTS goto :done
cl /nologo /O2 /MD /std:c11 /W4 /WX /Iupstream windows\core_test.c /Fotarget\core_test.obj /Fetarget\core_test.exe %LIBS% || goto :fail
target\core_test.exe "%DG_CORE_TESTS%" || goto :fail
:done
popd
exit /b 0
:fail
popd
exit /b 1

@echo off
rem Builds the AirGlide sign-in provider (target\provider\airglide-provider.dll). Needs Visual
rem Studio's C++ tools (found with vswhere). Exit code: non-zero when the build fails.
setlocal
rem Ask vswhere where Visual Studio is; a temp file avoids for-loop quoting around "(x86)".
"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath > "%TEMP%\airglide-vs.txt"
set /p VS=<"%TEMP%\airglide-vs.txt"
if not defined VS (echo Visual Studio C++ tools not found & exit /b 1)
call "%VS%\VC\Auxiliary\Build\vcvars64.bat" >nul || exit /b 1

set SRC=%~dp0
set OUT=%SRC%..\..\..\target\provider
if not exist "%OUT%" mkdir "%OUT%"
set FLAGS=/nologo /W4 /WX /EHsc /O2 /std:c++17 /permissive- /sdl /guard:cf /DUNICODE /D_UNICODE
set LFLAGS=/link /DEF:"%SRC%provider.def" /guard:cf /DYNAMICBASE /NXCOMPAT /HIGHENTROPYVA

cl %FLAGS% /LD "%SRC%provider.cpp" /Fe"%OUT%\airglide-provider.dll" /Fo"%OUT%\\" %LFLAGS% || exit /b 1

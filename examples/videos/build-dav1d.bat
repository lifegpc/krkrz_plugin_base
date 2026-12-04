@ECHO OFF
SETLOCAL

SET "DAV1D_ARCH=%~1"
IF /I "%DAV1D_ARCH%"=="x86" (
    SET "DAV1D_VCVARS_ARCH=x86"
) ELSE IF /I "%DAV1D_ARCH%"=="x64" (
    SET "DAV1D_VCVARS_ARCH=x64"
) ELSE (
    ECHO [ERROR] Expected x86 or x64, got "%DAV1D_ARCH%".
    EXIT /B 2
)

SET "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
IF NOT EXIST "%VSWHERE%" (
    ECHO [ERROR] vswhere.exe not found.
    EXIT /B 1
)

SET "_VS_DIR="
FOR /F "usebackq tokens=*" %%i IN (`"%VSWHERE%" -latest -prerelease -property installationPath`) DO (
    SET "_VS_DIR=%%i"
)
IF NOT DEFINED _VS_DIR (
    ECHO [ERROR] Visual Studio not found.
    EXIT /B 1
)

SET "DAV1D_SRC=%~dp0dav1d"
SET "DAV1D_BUILD=%~dp0dav1d-build-%DAV1D_ARCH%"
SET "DAV1D_REPO=https://code.videolan.org/videolan/dav1d.git"

IF NOT EXIST "%DAV1D_SRC%\.git" (
    ECHO [INFO] Cloning dav1d into "%DAV1D_SRC%" ...
    git clone "%DAV1D_REPO%" "%DAV1D_SRC%"
    IF ERRORLEVEL 1 EXIT /B 1
) ELSE (
    ECHO [INFO] Updating dav1d in "%DAV1D_SRC%" ...
    git -C "%DAV1D_SRC%" fetch --all --prune
    IF ERRORLEVEL 1 EXIT /B 1
    git -C "%DAV1D_SRC%" pull --ff-only
    IF ERRORLEVEL 1 EXIT /B 1
)

REM Keep the architecture-specific MSVC environment scoped to the native build.
SETLOCAL
CALL "%_VS_DIR%\VC\Auxiliary\Build\vcvarsall.bat" %DAV1D_VCVARS_ARCH%
IF ERRORLEVEL 1 (
    ECHO [ERROR] vcvarsall failed for %DAV1D_VCVARS_ARCH%.
    ENDLOCAL
    EXIT /B 1
)

IF EXIST "%DAV1D_BUILD%\build.ninja" (
    meson setup --reconfigure "%DAV1D_BUILD%" "%DAV1D_SRC%" ^
        --default-library=static ^
        --buildtype=release ^
        -Denable_tools=false ^
        -Denable_tests=false ^
        -Db_vscrt=mt ^
        -Dc_args=/MT ^
        -Dcpp_args=/MT
) ELSE (
    meson setup "%DAV1D_BUILD%" "%DAV1D_SRC%" ^
        --default-library=static ^
        --buildtype=release ^
        -Denable_tools=false ^
        -Denable_tests=false ^
        -Db_vscrt=mt ^
        -Dc_args=/MT ^
        -Dcpp_args=/MT
)
IF ERRORLEVEL 1 (
    ECHO [ERROR] dav1d Meson configuration failed.
    ENDLOCAL
    EXIT /B 1
)

meson compile -C "%DAV1D_BUILD%"
IF ERRORLEVEL 1 (
    ECHO [ERROR] dav1d compilation failed.
    ENDLOCAL
    EXIT /B 1
)

ENDLOCAL
EXIT /B 0

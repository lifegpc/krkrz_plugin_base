@ECHO OFF
SETLOCAL
PUSHD "%~dp0"

REM Default features include av1. With --no-default-features, only build dav1d
REM when av1 (or all features) is explicitly enabled.
SET "BUILD_AV1=1"
ECHO(%*| FINDSTR /I /C:"--no-default-features" >NUL
IF NOT ERRORLEVEL 1 (
    SET "BUILD_AV1="
    ECHO(%*| FINDSTR /I /R /C:"--features.*av1" /C:"-F.*av1" /C:"--all-features" >NUL
    IF NOT ERRORLEVEL 1 SET "BUILD_AV1=1"
)

IF NOT DEFINED BUILD_AV1 GOTO SKIP_DAV1D_BUILD
CALL "%~dp0build-dav1d.bat" x64
IF ERRORLEVEL 1 GOTO BUILD_FAILED
SET "DAV1D_BUILD=%~dp0dav1d-build-x64"
SET "PKG_CONFIG_PATH=%DAV1D_BUILD%\meson-uninstalled;%DAV1D_BUILD%\meson-private"
SET "PKG_CONFIG_ALLOW_CROSS=1"
SET "SYSTEM_DEPS_DAV1D_SEARCH_NATIVE=%DAV1D_BUILD%\src"

:SKIP_DAV1D_BUILD

SET "RUSTFLAGS=-C target-feature=+crt-static"
SET "C_STATIC_CRT=true"
cargo build --release --target x86_64-pc-windows-msvc %*
SET "BUILD_RESULT=%ERRORLEVEL%"
POPD
ENDLOCAL & EXIT /B %BUILD_RESULT%

:BUILD_FAILED
POPD
ENDLOCAL
EXIT /B 1

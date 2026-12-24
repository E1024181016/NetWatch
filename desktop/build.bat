@echo off
rem Rebuild NetWatch.exe (needs Rust and the Visual Studio C++ build tools; quit NetWatch first)
cd /d "%~dp0.."
cargo build --release --locked || exit /b 1
copy /y target\release\NetWatch.exe . >nul

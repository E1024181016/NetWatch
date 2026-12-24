@echo off
rem Rebuild NetWatch.exe (needs .NET 8 SDK)
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File make-icon.ps1 || exit /b 1
dotnet build -c Release -o out --nologo -v q || exit /b 1
copy /y out\NetWatch.exe .. >nul && copy /y out\NetWatch.dll .. >nul && copy /y out\NetWatch.runtimeconfig.json .. >nul

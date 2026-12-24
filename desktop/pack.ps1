# Build the release files: dist\NetWatch-<version>.exe and its third-party licenses
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$dist = "$root\dist"; New-Item -ItemType Directory -Force $dist | Out-Null
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
# Keep this computer's folder names out of the released file; separate folder so normal builds stay cached
$flags = $env:RUSTFLAGS; $env:RUSTFLAGS = "-C target-feature=+crt-static --remap-path-prefix=$cargoHome=cargo --remap-path-prefix=$root=netwatch"
Push-Location $root
try {
  cargo build --release --locked --target-dir target\pack
  if ($LASTEXITCODE) { throw 'build failed' }
  $crates = cargo tree --locked --prefix none -e normal --target x86_64-pc-windows-msvc -f '{p}|{l}' | ForEach-Object { $_ -replace ' \(\*\)$', '' } | Sort-Object -Unique
} finally { Pop-Location; $env:RUSTFLAGS = $flags }
$out = foreach ($c in $crates) {
  $m = [regex]::Match($c, '^(\S+) v([^ |]+)[^|]*\|(.*)$')
  if (!$m.Success -or $m.Groups[1].Value -eq 'netwatch') { continue }
  "===== $($m.Groups[1].Value) $($m.Groups[2].Value) ($($m.Groups[3].Value)) ====="
  Get-ChildItem "$cargoHome\registry\src\*\$($m.Groups[1].Value)-$($m.Groups[2].Value)\*" -File | Where-Object Name -match '^(LICEN[CS]E|COPYING|NOTICE)' | ForEach-Object { Get-Content $_.FullName -Raw -Encoding UTF8 }
}
$exe = "$dist\NetWatch-$version.exe"
Copy-Item "$root\target\pack\release\NetWatch.exe" $exe -Force
[IO.File]::WriteAllLines("$dist\NetWatch-$version-licenses.txt", [string[]]$out)
"$exe  $([math]::Round((Get-Item $exe).Length / 1MB, 1)) MB"
(Get-FileHash $exe -Algorithm SHA256).Hash

# Build the release files: dist\NetWatch-<version>.exe and the third-party licenses (also covers the APK)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$dist = "$root\dist"; New-Item -ItemType Directory -Force $dist | Out-Null
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
# Keep this computer's folder names out of the released file; separate folder so normal builds stay cached
$flags = $env:RUSTFLAGS; $env:RUSTFLAGS = "-C target-feature=+crt-static --remap-path-prefix=$cargoHome=cargo --remap-path-prefix=$root=netwatch"
Push-Location $root
try {
  cargo build --release --locked --bin NetWatch --target-dir target\pack
  if ($LASTEXITCODE) { throw 'build failed' }
  $crates = 'x86_64-pc-windows-msvc', 'aarch64-linux-android' | ForEach-Object { cargo tree --locked --prefix none -e normal --target $_ -f '{p}|{l}' } | ForEach-Object { $_ -replace ' \(\*\)$', '' } | Sort-Object -Unique
} finally { Pop-Location; $env:RUSTFLAGS = $flags }
$mit = 'Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions: The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software. THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.'
$out = foreach ($c in $crates) {
  $m = [regex]::Match($c, '^(\S+) v([^ |]+)[^|]*\|(.*)$')
  if (!$m.Success -or $m.Groups[1].Value -eq 'netwatch') { continue }
  "===== $($m.Groups[1].Value) $($m.Groups[2].Value) ($($m.Groups[3].Value)) ====="
  $dir = "$cargoHome\registry\src\*\$($m.Groups[1].Value)-$($m.Groups[2].Value)"
  $text = Get-ChildItem "$dir\*" -File | Where-Object Name -match '^(LICEN[CS]E|COPYING|NOTICE)' | ForEach-Object { Get-Content $_.FullName -Raw -Encoding UTF8 }
  if ($text) { $text; continue }
  # Some crates name their license but do not ship its text
  if ($m.Groups[3].Value -notmatch 'MIT') { Write-Warning "no license text: $c"; continue }
  $by = [regex]::Match((Get-Content "$dir\Cargo.toml" -Raw -Encoding UTF8), '(?s)authors = \[(.*?)\]').Groups[1].Value -replace '["\r\n]', '' -replace '\s+', ' '
  "Copyright (c) $($by.Trim(' ,'))`r`n`r`n$mit"
}
$exe = "$dist\NetWatch-$version.exe"
Copy-Item "$root\target\pack\release\NetWatch.exe" $exe -Force
[IO.File]::WriteAllLines("$dist\NetWatch-$version-licenses.txt", [string[]]$out)
"$exe  $([math]::Round((Get-Item $exe).Length / 1MB, 1)) MB"
(Get-FileHash $exe -Algorithm SHA256).Hash

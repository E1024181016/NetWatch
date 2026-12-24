# Build dist\NetWatch-<version>.apk. Needs Rust (aarch64/x86_64-linux-android targets) and the Android SDK, NDK and JDK.
# Uses the copies that ship with Unity unless ANDROID_TOOLS points to a folder with SDK, NDK and OpenJDK.
param([switch]$Debuggable)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot; $root = Split-Path $here
$tools = $env:ANDROID_TOOLS
if (!$tools) { $tools = Get-ChildItem "$env:ProgramFiles\Unity\Hub\Editor\*\Editor\Data\PlaybackEngines\AndroidPlayer" -Directory | Sort-Object FullName | Select-Object -Last 1 -ExpandProperty FullName }
if (!$tools) { throw 'Android tools not found; set ANDROID_TOOLS' }
# NDK wrapper scripts do not accept spaces in their own path
$ndk = (New-Object -ComObject Scripting.FileSystemObject).GetFolder("$tools\NDK").ShortPath
$llvm = "$ndk\toolchains\llvm\prebuilt\windows-x86_64\bin"
$bt = Get-ChildItem "$tools\SDK\build-tools" -Directory | Sort-Object { [version]$_.Name } | Select-Object -Last 1 -ExpandProperty FullName
$jar = "$tools\SDK\platforms\android-35\android.jar"
$jdk = "$tools\OpenJDK\bin"; $env:JAVA_HOME = "$tools\OpenJDK"
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "([^"]+)"').Groups[1].Value
$v = $version.Split('.'); $code = [int]$v[0] * 10000 + [int]$v[1] * 100 + [int]$v[2]
function Run { $exe, $rest = $args; & $exe @rest; if ($LASTEXITCODE) { throw "$(Split-Path $exe -Leaf) failed" } }

$w = "$root\target\apk"; if (Test-Path $w) { Remove-Item $w -Recurse -Force }
New-Item -ItemType Directory -Force "$w\classes", "$w\dex", "$w\gen", "$root\dist" | Out-Null
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$flags = $env:RUSTFLAGS
$env:RUSTFLAGS = "-C link-arg=-Wl,-z,max-page-size=16384 --remap-path-prefix=$cargoHome=cargo --remap-path-prefix=$root=netwatch"
Push-Location $root
try {
  foreach ($a in @('aarch64', 'arm64-v8a'), @('x86_64', 'x86_64')) {
    $t = $a[0]; $clang = "$llvm\$t-linux-android26-clang.cmd"
    Set-Item "Env:CC_${t}_linux_android" $clang; Set-Item "Env:AR_${t}_linux_android" "$llvm\llvm-ar.exe"
    Set-Item "Env:CARGO_TARGET_$($t.ToUpper())_LINUX_ANDROID_LINKER" $clang
    Run cargo build --release --locked --lib --target "$t-linux-android" --target-dir target\android -q
    New-Item -ItemType Directory -Force "$w\lib\$($a[1])" | Out-Null
    Copy-Item "target\android\$t-linux-android\release\libnetwatch_core.so" "$w\lib\$($a[1])"
  }
} finally { Pop-Location; $env:RUSTFLAGS = $flags }

Run "$bt\aapt2.exe" compile --dir "$here\res" -o "$w\res.zip"
$dbg = @(); if ($Debuggable) { $dbg = @('--debug-mode') }
Run "$bt\aapt2.exe" link -o "$w\app.apk" -I $jar --manifest "$here\AndroidManifest.xml" --java "$w\gen" --min-sdk-version 26 --target-sdk-version 34 --version-code $code --version-name $version @dbg "$w\res.zip"
$src = Get-ChildItem "$here\src", "$w\gen" -Recurse -Filter *.java | ForEach-Object FullName
Run "$jdk\javac.exe" --release 11 -encoding UTF-8 -nowarn -classpath $jar -d "$w\classes" @src
$cls = Get-ChildItem "$w\classes" -Recurse -Filter *.class | ForEach-Object FullName
Run "$jdk\java.exe" -cp "$bt\lib\d8.jar" com.android.tools.r8.D8 --release --min-api 26 --lib $jar --output "$w\dex" @cls
Run "$jdk\jar.exe" uf "$w\app.apk" -C "$w\dex" classes.dex
Run "$jdk\jar.exe" uf0 "$w\app.apk" -C $w lib
Run "$bt\zipalign.exe" -P 16 -f 4 "$w\app.apk" "$w\aligned.apk"

# The signing key stays on this computer. Without the same key, installed copies cannot be updated
$key = "$here\netwatch.jks"; $pass = "$here\netwatch.pass"
if (!(Test-Path $key)) {
  $b = New-Object byte[] 24; [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b)
  [IO.File]::WriteAllText($pass, [BitConverter]::ToString($b).Replace('-', ''))
  Run "$jdk\keytool.exe" -genkeypair -keystore $key '-storepass:file' $pass -alias netwatch -keyalg RSA -keysize 4096 -validity 20000 -dname 'CN=NetWatch'
}
$out = if ($Debuggable) { "$w\NetWatch-debug.apk" } else { "$root\dist\NetWatch-$version.apk" }
Run "$jdk\java.exe" -jar "$bt\lib\apksigner.jar" sign --ks $key --ks-pass "file:$pass" --ks-key-alias netwatch --v4-signing-enabled false --out $out "$w\aligned.apk"
Run "$jdk\java.exe" -jar "$bt\lib\apksigner.jar" verify $out
"$out  $([math]::Round((Get-Item $out).Length / 1MB, 1)) MB"
(Get-FileHash $out -Algorithm SHA256).Hash

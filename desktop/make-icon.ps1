# Generates netwatch.ico (256/48/32/16, embedded PNG). Keep this file ASCII: Windows PowerShell 5.1 misreads UTF-8 without BOM.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$imgs = foreach ($s in 256, 48, 32, 16) {
  $b = New-Object Drawing.Bitmap $s, $s; $g = [Drawing.Graphics]::FromImage($b); $g.SmoothingMode = 'AntiAlias'; $k = $s / 256
  $r = New-Object Drawing.RectangleF (14 * $k), (14 * $k), (228 * $k), (228 * $k)
  $f = New-Object Drawing.Drawing2D.LinearGradientBrush $r, ([Drawing.Color]::FromArgb(18, 66, 96)), ([Drawing.Color]::FromArgb(4, 13, 23)), 60
  $g.FillEllipse($f, $r)
  $thin = New-Object Drawing.Pen ([Drawing.Color]::FromArgb(110, 76, 201, 255)), ([Math]::Max(1, 4 * $k))
  if ($s -ge 32) { $g.DrawEllipse($thin, 78 * $k, 14 * $k, 100 * $k, 228 * $k); $g.DrawLine($thin, 14 * $k, 128 * $k, 242 * $k, 128 * $k) }
  $g.DrawEllipse((New-Object Drawing.Pen ([Drawing.Color]::FromArgb(76, 201, 255)), ([Math]::Max(1.5, 11 * $k))), $r)
  $cable = New-Object Drawing.Pen ([Drawing.Color]::FromArgb(228, 244, 251)), ([Math]::Max(1.5, 13 * $k)); $cable.StartCap = $cable.EndCap = 'Round'
  $g.DrawBezier($cable, 52 * $k, 172 * $k, 110 * $k, 180 * $k, 130 * $k, 80 * $k, 204 * $k, 92 * $k)
  $g.FillEllipse((New-Object Drawing.SolidBrush ([Drawing.Color]::FromArgb(251, 179, 21))), 102 * $k, 104 * $k, 46 * $k, 46 * $k)
  $g.Dispose(); $m = New-Object IO.MemoryStream; $b.Save($m, 'Png'); [pscustomobject]@{ S = $s; D = $m.ToArray() }
}
$w = New-Object IO.BinaryWriter ([IO.File]::Create((Join-Path $PSScriptRoot 'netwatch.ico')))
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$imgs.Count); $o = 6 + 16 * $imgs.Count
foreach ($i in $imgs) { $w.Write([byte]($i.S % 256)); $w.Write([byte]($i.S % 256)); $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]32); $w.Write([uint32]$i.D.Length); $w.Write([uint32]$o); $o += $i.D.Length }
foreach ($i in $imgs) { $w.Write([byte[]]$i.D) }
$w.Close()

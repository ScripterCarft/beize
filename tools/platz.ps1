# How much of this PC Beize takes, and what of it can go: Claude's chats of
# Beize and its WSL distribution, nothing of other projects. In Windows:
#   powershell -ExecutionPolicy Bypass -File \\wsl.localhost\Ubuntu-26.04\home\<user>\beize\tools\platz.ps1
# -Aufraeumen deletes or packs what is marked LOESCHBAR or PACKBAR.
# ASCII only: Windows PowerShell reads a file without a BOM as ANSI.
param(
    [switch]$Aufraeumen,
    [int]$Tage = 7,
    [string]$Distro = "Ubuntu-26.04",
    # The chats started in a directory named beize.
    [string]$Chats = "*-beize"
)

$claude = "$env:USERPROFILE\.claude"
$grenze = (Get-Date).AddDays(-$Tage)

Write-Host "== Claude: Beize-Chats"
$ordner = @(Get-ChildItem "$claude\projects" -Directory -Filter $Chats -ErrorAction SilentlyContinue)
if (-not $ordner) { "keine" }
foreach ($o in $ordner) {
    $proj = $o.FullName
    $alle = @(Get-ChildItem $proj -Filter *.jsonl | Sort-Object LastWriteTime -Descending)
    foreach ($c in $alle) {
        $id = $c.BaseName
        $mb = (Get-ChildItem "$proj\$id*" -Recurse -File -ErrorAction SilentlyContinue |
            Measure-Object Length -Sum).Sum / 1MB
        # The newest one stays, however old.
        $alt = ($c.LastWriteTime -lt $grenze) -and ($c.Name -ne $alle[0].Name)
        $mark = if ($alt) { "LOESCHBAR" } else { "" }
        "{0}  {1,7:N1} MB  {2}  {3}" -f $c.LastWriteTime.ToString("yyyy-MM-dd"), $mb, $id.Substring(0, 8), $mark
        if ($alt -and $Aufraeumen) {
            Remove-Item -Recurse -Force -ErrorAction SilentlyContinue -Path "$proj\$id.jsonl", "$proj\$id",
                "$claude\file-history\$id", "$claude\session-env\$id"
        }
    }
}

Write-Host "`n== In WSL (~)"
$sh = @'
cd ~
df -h / | awk 'NR==2 {print "belegt " $3 " von " $2}'
du -xsh beize/build beize/target upstream hw-logs scratch .cache 2>/dev/null
echo "-- upstream ueber 500 MB (Bauordner loeschbar, sobald docs/upstream.md den Punkt als erledigt fuehrt):"
du -xsm upstream/quellen/*/ 2>/dev/null | awk '$1 > 500 {print "   " $1 " MB  " $2}'
for d in $(find upstream/quellen -maxdepth 2 -type d -name build 2>/dev/null); do
  m=$(du -xsm "$d" 2>/dev/null | cut -f1); [ "$m" -gt 100 ] && echo "   Bauordner $d: $m MB (neu baubar)"; done
g=$(find upstream/quellen/*/.git/objects/pack -name 'tmp_pack_*' -mtime +1 2>/dev/null)
[ -n "$g" ] && echo "LOESCHBAR git-Muell: $(du -ch $g | tail -n 1 | cut -f1)" && [ "$AUFR" = 1 ] && rm -f $g
for d in $(find hw-logs -maxdepth 1 -name 'results-*' -type d -mtime +$TAGE); do
  echo "PACKBAR $d ($(du -sh "$d" | cut -f1))"
  [ "$AUFR" = 1 ] && mkdir -p hw-logs/archiv && p="hw-logs/archiv/${d##*/}.tar.zst" && tar -I 'zstd -19 -T0' -C hw-logs -cf "$p" "${d##*/}" && zstd -t -q "$p" && rm -rf "$d" && echo "   gepackt"
done
echo "-- lose im Home (gehoert dort nicht hin): $(find . -maxdepth 1 ! -name '.*' ! -name beize ! -name hw-logs ! -name upstream ! -name scratch -printf '%f ')"
echo "-- ~/scratch (Wegwerf-Arbeit; was eine Notiz nennt oder ein git-Baum ist, bleibt):"
find scratch -mindepth 1 -maxdepth 1 -mtime +$TAGE -printf '%f\n' | while IFS= read -r n; do
  if grep -rqF --include='*.md' --include='*.sh' -- "scratch/$n" beize/docs beize/ci beize/CLAUDE.md upstream/EINREICHEN.md upstream/vorgaenge upstream/werkzeuge; then
    echo "   GENANNT scratch/$n: erst an einen festen Platz"
  elif [ -n "$(find "scratch/$n" -maxdepth 3 -name .git -print -quit)" ]; then
    echo "   GIT scratch/$n: erst nachsehen, ob seine Commits woanders sind"
  else
    echo "   LOESCHBAR scratch/$n"
    [ "$AUFR" = 1 ] && rm -rf -- "scratch/$n"
  fi
done
[ "$AUFR" = 1 ] && sudo -n fstrim / >/dev/null
true
'@
$aufr = if ($Aufraeumen) { 1 } else { 0 }
$datei = "$env:TEMP\beize-platz.sh"
[IO.File]::WriteAllText($datei, (("AUFR=$aufr; TAGE=$Tage`n" + $sh) -replace "`r", ""))
$linux = '/mnt/' + $datei.Substring(0, 1).ToLower() + ($datei.Substring(2) -replace '\\', '/')
wsl.exe -d $Distro -- bash -l $linux
Remove-Item $datei

Write-Host "`n== WSL-Disk"
$wsl = Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Lxss\* |
    Where-Object { $_.DistributionName -eq $Distro }
$vhd = Get-Item (Join-Path $wsl.BasePath "ext4.vhdx")
"Datei: {0:N1} GB  ({1})" -f ($vhd.Length / 1GB), $vhd.FullName
"Viel groesser als 'belegt'? Wenn in $Distro nichts laeuft (Docker laeuft weiter):"
"  wsl --terminate $Distro; wsl --manage $Distro --compact"

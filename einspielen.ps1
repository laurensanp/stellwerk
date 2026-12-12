# Spielt den Stand aus diesem Repo in das installierte Stellwerk ein und startet es neu.
# Geht auch aus Claude heraus: kopiert nur in den bestehenden echten Ordner und lässt das laufende
# Stellwerk seinen Nachfolger selbst starten (so läuft er nicht im App-Paket der Claude-App).
$ErrorActionPreference = 'Stop'
$ziel = "$env:LOCALAPPDATA\stellwerk"
$paket = Get-ChildItem "$env:LOCALAPPDATA\Packages" -Directory -Filter 'Claude_*' -ErrorAction SilentlyContinue |
    ForEach-Object { Join-Path $_.FullName 'LocalCache\Local\stellwerk' } | Where-Object { Test-Path $_ }
if ($paket) {
    throw "Alte Kopie im Claude-Paketordner: $paket. Solange sie existiert, landen Kopien aus Claude dort. Nach einem Neustart vor dem Öffnen von Claude löschen."
}
if (-not (Test-Path "$ziel\stellwerk.exe")) { throw "$ziel ist nicht installiert." }

# die laufende exe lässt sich nicht überschreiben, aber umbenennen. Die erste Kopie macht der Nutzer selbst (MSIX).
$exe = "$PSScriptRoot\rust\target\release\stellwerk.exe"
if ((Test-Path "$ziel\stellwerk.exe") -and (Test-Path $exe)) {
    Remove-Item "$ziel\stellwerk.exe.alt" -Force -ErrorAction SilentlyContinue
    Rename-Item "$ziel\stellwerk.exe" 'stellwerk.exe.alt'
    Copy-Item $exe $ziel
}
Copy-Item "$PSScriptRoot\install.ps1" $ziel -Force   # aus ihr liest das Stellwerk seine Version
$einst = Get-Content "$ziel\einstellungen.json" -Raw | ConvertFrom-Json
$url = "http://localhost:$($einst.port)"
$kopf = @{ 'X-Stellwerk' = '1' }
# bei lokal_anmelden kommt ein Skript nur mit dem lokalen Schlüssel hinein
$sf = Join-Path $ziel 'api-schluessel.txt'
if (Test-Path $sf) { $kopf['X-Stellwerk-Schluessel'] = (Get-Content $sf -Raw).Trim() }
$vorher = (Invoke-RestMethod "$url/api/projekte" -Headers $kopf).projekte | Where-Object selbst | ForEach-Object { $_.prozesse.pid }
Invoke-RestMethod "$url/api/aktion" -Method Post -Headers $kopf -ContentType 'application/json' `
    -Body (@{ p = 'stellwerk'; was = 'neustart' } | ConvertTo-Json) | Out-Null
for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 500
    # Zeitgrenze: eine Anfrage an den gerade beendeten Vorgänger wartet sonst 100 s
    try { $jetzt = (Invoke-RestMethod "$url/api/projekte" -Headers $kopf -TimeoutSec 3).projekte | Where-Object selbst | ForEach-Object { $_.prozesse.pid } } catch { continue }
    if ($jetzt -and -not ($jetzt | Where-Object { $vorher -contains $_ })) { "Eingespielt, Stellwerk läuft neu (PID $($jetzt -join ', '))."; exit 0 }
}
throw 'Das Stellwerk hat sich nach 20 s nicht neu gemeldet. stellwerk.log im Installordner ansehen.'

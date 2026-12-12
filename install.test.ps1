# Prueft den Umzug aus install.ps1 in einem Wegwerf-Ordner. Startet und beendet nichts.
#   powershell -NoProfile -ExecutionPolicy Bypass -File install.test.ps1 [-Netz]     (-Netz laedt wirklich von GitHub)
param([switch]$Netz)
$ErrorActionPreference = 'Stop'
$echt = $env:LOCALAPPDATA, $env:TEMP
$w = Join-Path $env:TEMP "stellwerk-test-$PID"
$text = [IO.File]::ReadAllText("$PSScriptRoot\install.ps1")
foreach ($o in 'Startup', 'Programs') { $text = $text.Replace("[Environment]::GetFolderPath('$o')", "'$w\$o'") }
if ($text -match 'GetFolderPath') { throw 'Ein Ordner ist nicht ersetzt.' }

# Attrappen: Funktionen gehen vor Cmdlets
$script:gestartet = @(); $script:bereit = $true; $script:online = $true; $script:wahl = '0'
function Start-Process { $script:gestartet += $args[0]; @{ Id = 1 } }
function Get-CimInstance { }
function Start-Sleep { }
function Get-NetTCPConnection { $script:bereit }
function Read-Host { $script:wahl }
if (-not $Netz) {
    function Invoke-WebRequest($Uri, $OutFile) {
        if (-not $script:online) { throw 'kein Netz' }
        [IO.File]::WriteAllText($OutFile, 'neu')
    }
}
function Soll($was, $ok) { if (-not $ok) { throw "FEHLER: $was" }; "ok  $was" }
function Los { & ([scriptblock]::Create($text)) *> $null }
function Stand { (Get-ChildItem "$w\leitstand", "$w\Startup" -Recurse -File -Force | Sort-Object FullName | ForEach-Object { $_.FullName + (Get-FileHash $_.FullName).Hash }) -join "`n" }

try {
    $env:LOCALAPPDATA = $w; $env:TEMP = "$w\temp"
    New-Item -ItemType Directory "$w\leitstand\autostart-aus", "$w\Startup", "$w\Programs", "$w\temp" | Out-Null
    $alt = @{
        'leitstand.exe' = 'alt'; 'install.ps1' = 'alt'; 'einstellungen.json' = '{ "port": 8123 }'; 'nutzer.json' = '[]'; 'sitzungen.json' = '{}'
        'planung.json' = '{"karten": [{"projekt": "leitstand", "titel": "Größe im leitstand"}]}'; 'planung-archiv.json' = '{}'; 'verlauf.jsonl' = '{}'
        'api-schluessel.txt' = 'k'; '.env' = "# ä`r`nLEITSTAND_GITHUB_CLIENT_ID=LEITSTAND_x`r`n LEITSTAND_PORT=1"
        'autostart-aus\app.lnk' = 'a'; 'autostart-aus\leitstand.lnk' = 'b'; '..\Startup\leitstand.lnk' = 'c'; '..\Programs\leitstand.lnk' = 'd'
    }
    foreach ($k in $alt.Keys) { [IO.File]::WriteAllText("$w\leitstand\$k", $alt[$k]) }
    $vorher = Stand

    if (-not $Netz) {
        $script:online = $false
        try { Los; $f = $false } catch { $f = $true }
        Soll 'ohne Netz bleibt alles, wie es war' ($f -and (Stand) -eq $vorher -and -not (Test-Path "$w\stellwerk") -and -not $gestartet)
        $script:online = $true
    }
    $script:bereit = $false
    try { Los; $f = $false } catch { $f = $true }
    Soll 'startet das Neue nicht, laeuft das Alte weiter' ($f -and (Stand) -eq $vorher -and -not (Test-Path "$w\stellwerk*") -and $gestartet[-1] -eq "$w\Startup\leitstand.lnk")

    $script:bereit = $true
    Los
    $n = "$w\stellwerk"
    Soll 'Daten gleich' (-not ('einstellungen.json', 'nutzer.json', 'sitzungen.json', 'planung-archiv.json', 'verlauf.jsonl', 'api-schluessel.txt', 'autostart-aus\app.lnk' | Where-Object { [IO.File]::ReadAllText("$n\$_") -cne $alt[$_] }))
    Soll '.env umbenannt, Werte gleich' ([IO.File]::ReadAllText("$n\.env") -ceq "# ä`r`nSTELLWERK_GITHUB_CLIENT_ID=LEITSTAND_x`r`n STELLWERK_PORT=1")
    Soll 'Karten haengen am neuen Namen, Titel gleich' ([IO.File]::ReadAllText("$n\planung.json") -ceq '{"karten": [{"projekt": "stellwerk", "titel": "Größe im leitstand"}]}')
    Soll 'kein BOM' ([IO.File]::ReadAllBytes("$n\.env")[0] -eq 35)
    Soll 'Autostart zeigt auf das Neue, alter Link in der Sicherung' ((New-Object -ComObject WScript.Shell).CreateShortcut("$w\Startup\stellwerk.lnk").TargetPath -like '*\stellwerk\stellwerk.exe' -and -not (Test-Path "$w\Startup\leitstand.lnk") -and -not (Test-Path "$w\Programs\leitstand.lnk") -and (Test-Path "$w\leitstand\leitstand.lnk"))
    Soll 'alter Ordner ist kein Projekt mehr, aber vollstaendig' (-not (Test-Path "$w\leitstand\install.ps1") -and -not (Test-Path "$n\autostart-aus\leitstand.lnk") -and -not ($alt.Keys | Where-Object { $_ -notlike '..*' -and $_ -ne 'install.ps1' -and -not (Test-Path "$w\leitstand\$_") }))
    if ($Netz) { 'sha256 ' + (Get-FileHash "$n\stellwerk.exe").Hash }

    [IO.File]::WriteAllText("$n\planung.json", 'neuer Stand')
    $script:wahl = '1'; Los
    Soll 'Update laesst die Daten in Ruhe' ([IO.File]::ReadAllText("$n\planung.json") -eq 'neuer Stand')
    $script:wahl = '3'; Los
    Soll 'Uninstall entfernt nur das Neue' (-not (Test-Path $n) -and (Test-Path "$w\leitstand\planung.json") -and (Test-Path "$w\Startup\app.lnk"))
    Los
    Soll 'Neuinstallation holt keine alten Daten zurueck' ((Test-Path "$n\stellwerk.exe") -and -not (Test-Path "$n\planung.json"))
} finally {
    $env:LOCALAPPDATA, $env:TEMP = $echt
    Remove-Item -Recurse -Force $w -ErrorAction SilentlyContinue
}

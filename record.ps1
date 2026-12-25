# Records DC Universe Online for the DCUO Rebirth private server, right in this window. Nothing gets installed.
#   powershell -c "irm https://raw.githubusercontent.com/BeLikeBrett/dcuo-rebirth-private-server/main/record.ps1 | iex"
# It gets the recorder from the newest release, checks it, runs it, and deletes it again.

& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # the bar makes downloads many times slower
    $from = if ($env:DCUO_RECORD_FROM) { $env:DCUO_RECORD_FROM } else { 'https://github.com/BeLikeBrett/dcuo-rebirth-private-server/releases/latest/download' }
    $name = 'dcuo-record-windows.exe'
    $folder = Join-Path $env:LOCALAPPDATA 'dcuo-rebirth\record'

    if ($Host.Name -ne 'ConsoleHost') {
        Write-Host "`n  Run this in PowerShell or cmd, not in the script editor.`n" -ForegroundColor Red
        return
    }
    Write-Host "`n  Getting the recorder..." -ForegroundColor DarkGray
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        New-Item -ItemType Directory -Force $folder | Out-Null
        $program = Join-Path $folder $name
        try {
            Invoke-WebRequest "$from/$name" -OutFile $program -UseBasicParsing
            Invoke-WebRequest "$from/$name.sha256" -OutFile "$program.sha256" -UseBasicParsing
        } catch { throw "Couldn't download it. Are you online?" }
        $wanted = ((Get-Content "$program.sha256" -Raw).Trim() -split '\s+')[0]
        if ((Get-FileHash $program -Algorithm SHA256).Hash -ne $wanted) { throw 'The download is damaged. Try again.' }
        & $program
    } catch {
        Write-Host "  $($_.Exception.Message)`n" -ForegroundColor Red
    } finally {
        Remove-Item $folder -Recurse -Force -ErrorAction SilentlyContinue
    }
}

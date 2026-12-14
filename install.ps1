# Memasang atau memperbarui Flow12 di Windows.
& {
  $ErrorActionPreference = "Stop"
  $ProgressPreference = "SilentlyContinue"
  [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

  $rilis = Invoke-RestMethod "https://api.github.com/repos/MEA-Ecosystem/Flow12/releases/latest"
  $aset = $rilis.assets | Where-Object { $_.name -like "*-setup.exe" } | Select-Object -First 1
  if (-not $aset) { throw "Rilis terbaru belum punya installer Windows." }

  $berkas = Join-Path $env:TEMP $aset.name
  Write-Host "Mengunduh Flow12 $($rilis.tag_name)..."
  Invoke-WebRequest $aset.browser_download_url -OutFile $berkas -UseBasicParsing
  Write-Host "Membuka installer..."
  Start-Process $berkas -Wait
  Remove-Item $berkas
  Write-Host "Selesai."
}

# Runs one job of tests/windows/windows-test.mjs inside the visible hc session
# on the Windows machine, so a person attached to that session watches it live.
#
# The Linux side writes the job (D:\Projects\.morph-test\jobs\<Id>.cmd) and the
# command it shows (<Id>.txt), then types `& '...\run.ps1' -Id <Id>` into the
# session. Output goes to the pane and to D:\Projects\logs\<Id>.log. The log
# always ends with `=== END <Id> exit <code>`, also after Ctrl+C, which is
# what the Linux side waits for.
param(
  [Parameter(Mandatory = $true)]
  [ValidatePattern('^[0-9]{8}-[0-9]{6}-[a-z0-9-]+$')]
  [string]$Id
)

$root  = 'D:\Projects'
$job   = Join-Path $root ".morph-test\jobs\$Id.cmd"
$shown = Join-Path $root ".morph-test\jobs\$Id.txt"
$log   = Join-Path $root "logs\$Id.log"
New-Item -ItemType Directory -Force -Path (Split-Path $log) | Out-Null

$what = if (Test-Path -LiteralPath $shown) { (Get-Content -LiteralPath $shown -Raw).Trim() } else { $job }
"=== START $Id $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss') :: $what" | Tee-Object -FilePath $log

$code = 'interrupted'
try {
  # cmd.exe, not PowerShell, runs the job: PowerShell turns every stderr line
  # of a native command into an error record. `2>&1` inside cmd merges both
  # streams before PowerShell sees them.
  cmd /d /c "$job 2>&1" | Tee-Object -FilePath $log -Append
  $code = $LASTEXITCODE
} finally {
  # Add-Content and Write-Host still work while a Ctrl+C stops the pipeline.
  $end = "=== END $Id exit $code $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')"
  Add-Content -LiteralPath $log -Value $end
  Write-Host $end
}

@echo off
REM Manual provisioning trigger for the Morph Windows test VM.
REM
REM Run this from the seed CD while logged on as `setup`:
REM     D:\provision.cmd
REM
REM It exists so the PowerShell execution policy never has to be discussed:
REM the policy blocks provision.ps1 when it is invoked directly, which is a
REM confusing failure ("running scripts is disabled on this system").
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0provision.ps1" %*
pause

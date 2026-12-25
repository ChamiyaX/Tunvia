@echo off
rem Run inside the test VM. Asks for administrator rights, then runs setup-ssh.ps1.
powershell -NoProfile -Command "Start-Process powershell -Verb RunAs -ArgumentList '-NoProfile -NoExit -ExecutionPolicy Bypass -File \"%~dp0setup-ssh.ps1\" -Remove'"

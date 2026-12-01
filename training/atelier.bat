@echo off
cd /d "%~dp0"
title Atelier Notitia

rem First launch on this PC: install.bat creates .venv and the right PyTorch.
if not exist .venv\Scripts\python.exe (
    echo Premiere fois sur ce PC : installation, quelques minutes...
    call install.bat
)
if not exist .venv\Scripts\python.exe (
    echo L'installation n'a pas abouti : relis les messages au-dessus.
    pause
    exit /b 1
)

echo Verification de la machine...
.venv\Scripts\python.exe -X utf8 -m notitia_train check
echo.
echo Ouverture de l'atelier dans le navigateur. Garde cette fenetre ouverte ; Ctrl+C pour arreter.
.venv\Scripts\python.exe -X utf8 -m notitia_train studio
pause

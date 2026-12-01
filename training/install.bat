@echo off
cd /d "%~dp0"
where py >nul 2>nul
if errorlevel 1 goto plain_python

py -3.13 -c "pass" >nul 2>nul
if errorlevel 1 goto any_py
py -3.13 install.py %*
goto done

:any_py
py -3 install.py %*
goto done

:plain_python
python install.py %*

:done
pause

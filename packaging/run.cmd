@echo off
rem N-OSI NeWS: запуск без аргументов — посмотреть, потом открыть окно.
setlocal
cd /d "%~dp0"

if not exist nosi-news.exe (
  echo Не найден nosi-news.exe рядом с этим файлом.
  pause
  exit /b 1
)

echo.
echo   N-OSI NeWS
echo   -----------
echo   1. Показать демо-кадры (demo\*.png)
echo   2. Открыть живое окно
echo   3. Проверить окружение (--doctor)
echo   4. Справка
echo.
set /p choice="Выбор [1]: "
if "%choice%"=="" set choice=1

if "%choice%"=="1" (
  nosi-news.exe --demo
  echo.
  echo Кадры лежат в demo\ — открой их в проводнике.
  start "" "%~dp0demo"
  pause
  exit /b 0
)
if "%choice%"=="2" (
  nosi-news.exe --window
  exit /b 0
)
if "%choice%"=="3" (
  nosi-news.exe --doctor
  pause
  exit /b 0
)
nosi-news.exe --help
pause

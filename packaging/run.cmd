@echo off
rem N-OSI NeWS — простой запуск: два клика, без терминала и флагов.
chcp 65001 >nul
setlocal
cd /d "%~dp0"

if not exist nosi-news.exe (
  echo.
  echo   Не найден файл nosi-news.exe рядом с этим ярлыком.
  echo   Распакуйте архив целиком в одну папку и запустите снова.
  echo.
  pause
  exit /b 1
)

:MENU
cls
echo.
echo   +----------------------------------------------+
echo   ^|              N-OSI NeWS                      ^|
echo   ^|   рабочий стол, который живёт в сети         ^|
echo   +----------------------------------------------+
echo.
echo    1. Посмотреть, как это выглядит   (картинки)
echo    2. Поработать в окне              (мышь, клавиши)
echo    3. Проверить компьютер            (что здесь доступно)
echo    4. Что вообще можно?              (справка)
echo    0. Выход
echo.
set /p choice=  Выберите цифру и нажмите Enter [1]: 
if "%choice%"=="" set choice=1

if "%choice%"=="1" goto DEMO
if "%choice%"=="2" goto WINDOW
if "%choice%"=="3" goto DOCTOR
if "%choice%"=="4" goto HELP
if "%choice%"=="0" exit /b 0
goto MENU

:DEMO
cls
echo   Делаю картинки... это займёт секунду.
nosi-news.exe --demo
echo.
echo   Готово. Сейчас откроется папка demo — там шесть картинок:
echo     стол, панель, два экрана, блокировка, плоскости, HDR.
echo.
start "" "%~dp0demo"
echo   Нажмите любую клавишу, чтобы вернуться в меню.
pause >nul
goto MENU

:WINDOW
cls
echo   Открываю окно. Внутри:
echo     - тащите окна мышью, колесо — зум, Esc — выход;
echo     - Alt+Tab — переключение, Ctrl+Shift+Q — закрыть окно;
echo     - клик по карте справа внизу — перелет камеры.
echo.
nosi-news.exe --window
goto MENU

:DOCTOR
cls
nosi-news.exe --doctor
echo.
echo   Нажмите любую клавишу, чтобы вернуться в меню.
pause >nul
goto MENU

:HELP
cls
nosi-news.exe --help
echo.
echo   Нажмите любую клавишу, чтобы вернуться в меню.
pause >nul
goto MENU

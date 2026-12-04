#!/bin/sh
# N-OSI NeWS: меню запуска без аргументов.
set -e
cd "$(dirname "$0")"

if [ ! -x ./nosi-news ]; then
  echo "Рядом нет исполняемого nosi-news"
  exit 1
fi

echo
echo "  N-OSI NeWS"
echo "  -----------"
echo "  1. Демо-кадры (demo/*.png)"
echo "  2. Живое окно"
echo "  3. Проверить окружение"
echo "  4. Wayland-сессия (Linux, Xwayland)"
echo "  5. Справка"
printf "Выбор [1]: "
read -r choice
case "${choice:-1}" in
  1) ./nosi-news --demo; echo "кадры в demo/" ;;
  2) ./nosi-news --window ;;
  3) ./nosi-news --doctor ;;
  4) ./nosi-news --session ;;
  *) ./nosi-news --help ;;
esac

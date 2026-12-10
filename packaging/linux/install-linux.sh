#!/usr/bin/env bash
set -euo pipefail

INSTALL_DIR="${HOME}/.local/bin"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [[ "${1:-}" == "--uninstall" ]]; then
  echo "[XConversion] Removendo integracao Linux..."
  if [[ -x "${INSTALL_DIR}/xconversion-cli" ]]; then
    "${INSTALL_DIR}/xconversion-cli" uninstall-menu || true
  fi
  rm -f "${INSTALL_DIR}/xconversion" "${INSTALL_DIR}/xconversion-cli"
  echo "[XConversion] Removido."
  exit 0
fi

mkdir -p "${INSTALL_DIR}"
install -m 755 "${SCRIPT_DIR}/xconversion" "${INSTALL_DIR}/xconversion"
install -m 755 "${SCRIPT_DIR}/xconversion-cli" "${INSTALL_DIR}/xconversion-cli"

"${INSTALL_DIR}/xconversion-cli" install-menu --exe "${INSTALL_DIR}/xconversion"

echo ""
echo "[XConversion] Instalado em ${INSTALL_DIR}!"
echo "Menus de contexto configurados para KDE Dolphin, GNOME Nautilus e Nemo."
echo "Execute '${INSTALL_DIR}/xconversion' para abrir o painel AMOLED."

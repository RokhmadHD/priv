#!/usr/bin/env bash
# Installer priv: build release, pasang binary ke PATH, siapkan config awal.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX=""
BUILD=1
INSTALL_MCP=1
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/priv"
CONFIG_FILE="$CONFIG_DIR/config.json"

usage() {
    cat <<EOF
Pemakaian: ./install.sh [opsi]
  --prefix <dir>   Direktori instalasi (default: /usr/local bila bisa ditulis, jika tidak ~/.local)
  --no-build       Pakai target/release/priv yang sudah ada
  --no-mcp         Jangan pasang binary private-mcp
  --config <file>  Path config yang dipakai/diperiksa (default: ~/.config/priv/config.json)
  -h, --help       Tampilkan bantuan ini

Setelah selesai, jalankan: priv
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) PREFIX="${2:?--prefix butuh argumen}"; shift 2 ;;
        --no-build) BUILD=0; shift ;;
        --no-mcp) INSTALL_MCP=0; shift ;;
        --config) CONFIG_FILE="${2:?--config butuh argumen}"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "Opsi tidak dikenal: $1" >&2; usage >&2; exit 1 ;;
    esac
done

if [ -z "$PREFIX" ]; then
    if [ -w /usr/local/bin ] || [ -w /usr/local ]; then
        PREFIX="/usr/local"
    else
        PREFIX="$HOME/.local"
    fi
fi
BIN_DIR="$PREFIX/bin"
PRIV_BIN="$BIN_DIR/priv"

# 1. Build release
if [ "$BUILD" -eq 1 ]; then
    echo "==> Build release priv…"
    (cd "$SCRIPT_DIR" && cargo build --release)
fi
SRC_BIN="$SCRIPT_DIR/target/release/priv"
if [ ! -x "$SRC_BIN" ]; then
    echo "Error: $SRC_BIN tidak ditemukan. Jalankan tanpa --no-build." >&2
    exit 1
fi

# 2. Tentukan cara menulis ke BIN_DIR (langsung atau sudo)
SUDO=""
if ! mkdir -p "$BIN_DIR" 2>/dev/null || [ ! -w "$BIN_DIR" ]; then
    if command -v sudo >/dev/null 2>&1; then
        SUDO="sudo"
        sudo mkdir -p "$BIN_DIR"
    else
        echo "Error: tidak punya izin menulis ke $BIN_DIR dan sudo tidak tersedia." >&2
        exit 1
    fi
fi

# 3. Pasang private-mcp (opsional)
MCP_DEST=""
if [ "$INSTALL_MCP" -eq 1 ]; then
    for cand in \
        "${PRIVATE_MCP_BIN:-}" \
        "$SCRIPT_DIR/../private-mcp/target/release/private-mcp" \
        "$(command -v private-mcp 2>/dev/null || true)"
    do
        if [ -n "$cand" ] && [ -x "$cand" ] && [ "$cand" != "$BIN_DIR/private-mcp" ]; then
            echo "==> Pasang private-mcp ke $BIN_DIR/private-mcp"
            $SUDO install -m 0755 "$cand" "$BIN_DIR/private-mcp"
            MCP_DEST="$BIN_DIR/private-mcp"
            break
        fi
    done
    if [ -z "$MCP_DEST" ] && [ -x "$BIN_DIR/private-mcp" ]; then
        MCP_DEST="$BIN_DIR/private-mcp"
    fi
fi

# 4. Pasang priv
echo "==> Pasang priv ke $PRIV_BIN"
$SUDO install -m 0755 "$SRC_BIN" "$PRIV_BIN"

# 5. Siapkan config awal bila belum ada
if [ ! -f "$CONFIG_FILE" ]; then
    echo "==> Buat config awal di $CONFIG_FILE"
    mkdir -p "$CONFIG_DIR"
    WORKSPACE="$HOME"
    if [ -d "$HOME/Desktop/projects" ]; then
        WORKSPACE="$HOME/Desktop/projects"
    fi
    if [ -z "$MCP_DEST" ] && [ -x "$SCRIPT_DIR/../private-mcp/target/release/private-mcp" ]; then
        MCP_DEST="$SCRIPT_DIR/../private-mcp/target/release/private-mcp"
    fi
    [ -z "$MCP_DEST" ] && MCP_DEST="private-mcp"
    sed \
        -e "s|__WORKSPACE__|$WORKSPACE|g" \
        -e "s|__MCP_BIN__|$MCP_DEST|g" \
        "$SCRIPT_DIR/config.example.json" > "$CONFIG_FILE"
    chmod 600 "$CONFIG_FILE"
    echo "    Edit $CONFIG_FILE untuk mengisi provider, API key, dan model."
else
    echo "==> Config sudah ada: $CONFIG_FILE (dibiarkan apa adanya)"
fi

# 6. Pastikan BIN_DIR ada di PATH
case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *)
        echo
        echo "Catatan: $BIN_DIR belum ada di PATH."
        SHELL_RC=""
        case "${SHELL:-}" in
            *zsh) SHELL_RC="$HOME/.zshrc" ;;
            *bash) SHELL_RC="$HOME/.bashrc" ;;
        esac
        if [ -n "$SHELL_RC" ]; then
            echo "Tambahkan baris ini ke $SHELL_RC:"
            echo "  export PATH=\"$BIN_DIR:\$PATH\""
        else
            echo "Tambahkan $BIN_DIR ke PATH kamu."
        fi
        ;;
esac

echo
echo "Selesai. Jalankan: priv"
if [ "$BIN_DIR" != "/usr/local/bin" ] && [ "$BIN_DIR" != "$HOME/.local/bin" ]; then
    echo "(binary terpasang di $PRIV_BIN)"
fi

#!/usr/bin/env bash
# Installer priv — chatbot TUI hemat token.
# Mendukung: install dari source (cargo build) atau dari GitHub Release (binary siap pakai,
# termasuk Android/Termux aarch64). Tampilan terminal bergaya TUI.
set -eo pipefail

REPO="RokhmadHD/priv"
PROJECT="priv"
SRC_FILE="${BASH_SOURCE[0]:-$0}"
if [ -f "$SRC_FILE" ]; then
    SCRIPT_DIR="$(cd "$(dirname "$SRC_FILE")" && pwd)"
else
    SCRIPT_DIR="$(pwd)"
fi

PREFIX=""
BUILD=1
INSTALL_MCP=1
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/priv"
CONFIG_FILE="$CONFIG_DIR/config.json"
MODE="auto"       # auto | source | release
TAG=""
DRY_NOTES=()

# ────────────────────────────── Warna & tampilan ──────────────────────────────
if [ -t 1 ] && [ -z "${NO_COLOR:-}" ] && [ "${TERM:-dumb}" != "dumb" ]; then
    TTY=1
    if [ "$(tput colors 2>/dev/null || echo 8)" -ge 256 ]; then
        BOLD=$'\e[1m'; DIM=$'\e[2m'; RESET=$'\e[0m'
        CYAN=$'\e[38;5;51m'; BLUE=$'\e[38;5;39m'; MAG=$'\e[38;5;213m'
        PINK=$'\e[38;5;205m'; GREEN=$'\e[38;5;114m'; YELLOW=$'\e[38;5;221m'
        RED=$'\e[38;5;203m'; GRAY=$'\e[38;5;245m'; WHITE=$'\e[38;5;255m'
    else
        BOLD=$'\e[1m'; DIM=$'\e[2m'; RESET=$'\e[0m'
        CYAN=$'\e[36m'; BLUE=$'\e[34m'; MAG=$'\e[35m'
        PINK=$'\e[35m'; GREEN=$'\e[32m'; YELLOW=$'\e[33m'
        RED=$'\e[31m'; GRAY=$'\e[90m'; WHITE=$'\e[37m'
    fi
else
    TTY=0
    BOLD=""; DIM=""; RESET=""; CYAN=""; BLUE=""; MAG=""; PINK=""; GREEN=""
    YELLOW=""; RED=""; GRAY=""; WHITE=""
fi

ANIM=$TTY
LOG_FILE="$(mktemp "${TMPDIR:-/tmp}/priv-install.XXXXXX.log")"
TMP_WORK=""
cleanup() {
    rm -f "$LOG_FILE" 2>/dev/null || true
    [ -n "$TMP_WORK" ] && rm -rf "$TMP_WORK" 2>/dev/null || true
}
trap cleanup EXIT

SPIN_FRAMES=("⠋" "⠙" "⠹" "⠸" "⠼" "⠴" "⠦" "⠧" "⠇" "⠏")
BAR_FULL="█"
BAR_EMPTY="░"

banner() {
    printf '\n'
    if [ "$TTY" -eq 1 ]; then
        printf '  %s██████╗ %s██████╗ %s██╗%s██╗   ██╗%s\n' "$CYAN" "$BLUE" "$MAG" "$PINK" "$RESET"
        printf '  %s██╔══██╗%s██╔══██╗%s██║%s██║   ██║%s\n' "$CYAN" "$BLUE" "$MAG" "$PINK" "$RESET"
        printf '  %s██████╔╝%s██████╔╝%s██║%s██║   ██║%s\n' "$CYAN" "$BLUE" "$MAG" "$PINK" "$RESET"
        printf '  %s██╔═══╝ %s██╔══██╗%s██║%s╚██╗ ██╔╝%s\n' "$CYAN" "$BLUE" "$MAG" "$PINK" "$RESET"
        printf '  %s██║     %s██║  ██║%s██║%s ╚████╔╝ %s\n' "$CYAN" "$BLUE" "$MAG" "$PINK" "$RESET"
        printf '  %s╚═╝     %s╚═╝  ╚═╝%s╚═╝%s  ╚═══╝  %s\n' "$CYAN" "$BLUE" "$MAG" "$PINK" "$RESET"
    else
        printf '  P R I V\n'
    fi
    printf '  %s╭────────────────────────────────────────────╮%s\n' "$GRAY" "$RESET"
    printf '  %s│%s  %sChatbot TUI Hemat Token%s  %s•  Installer%s     %s│%s\n' "$GRAY" "$RESET" "$WHITE" "$RESET" "$DIM" "$RESET" "$GRAY" "$RESET"
    printf '  %s╰────────────────────────────────────────────╯%s\n' "$GRAY" "$RESET"
    printf '\n'
}

step() {
    printf '  %s%s▸ %s/%s%s %s%s%s\n' "$BOLD" "$MAG" "$1" "$2" "$RESET" "$BOLD" "$3" "$RESET"
}

ok()   { printf '  %s✔%s %s\n' "$GREEN" "$RESET" "$*"; }
warn() { printf '  %s⚠%s %s\n' "$YELLOW" "$RESET" "$*"; }
err()  { printf '  %s✖%s %s\n' "$RED" "$RESET" "$*" >&2; }
detail() { printf '    %s%s%s\n' "$GRAY" "$*" "$RESET"; }

# Jalankan perintah dengan spinner (kalau TTY) dan log tersembunyi.
run_spin() {
    local label="$1"; shift
    if [ "$ANIM" -eq 1 ]; then
        "$@" >"$LOG_FILE" 2>&1 &
        local pid=$! i=0 rc=0
        while kill -0 "$pid" 2>/dev/null; do
            printf '\r  %s%s%s %s' "$CYAN" "${SPIN_FRAMES[$((i % ${#SPIN_FRAMES[@]}))]}" "$RESET" "$label"
            i=$((i + 1))
            sleep 0.08
        done
        wait "$pid" || rc=$?
        printf '\r\e[2K'
        if [ "$rc" -eq 0 ]; then
            ok "$label"
        else
            err "$label"
            tail -n 25 "$LOG_FILE" >&2 || true
            return "$rc"
        fi
    else
        printf '  %s…%s %s\n' "$DIM" "$RESET" "$label"
        if "$@" >"$LOG_FILE" 2>&1; then
            ok "$label"
        else
            err "$label"
            tail -n 25 "$LOG_FILE" >&2 || true
            return 1
        fi
    fi
}

usage() {
    banner
    cat <<EOF
  ${BOLD}Pemakaian:${RESET} ./install.sh [opsi]

  ${CYAN}Mode instalasi${RESET}
    (default)          Build dari source bila di dalam repo; jika tidak, ambil dari Release
    --release          Paksa ambil binary dari GitHub Release (tag terbaru)
    --tag <tag>        Tag rilis yang dipakai (mis. v0.1.0); implisit --release
    --no-build         Pakai target/release/priv yang sudah ada (mode source)

  ${CYAN}Opsi${RESET}
    --prefix <dir>     Direktori instalasi (default: /usr/local bila bisa ditulis, jika tidak ~/.local)
    --no-mcp           Jangan pasang binary private-mcp
    --config <file>    Path config (default: ~/.config/priv/config.json)
    -h, --help         Tampilkan bantuan ini

  ${CYAN}Lingkungan${RESET}
    GITHUB_TOKEN / GH_TOKEN   Token untuk mengunduh rilis repo privat (opsional bila gh CLI login)
    PRIV_VERSION              Sama seperti --tag
    NO_COLOR=1                Matikan warna

  ${GRAY}Contoh:${RESET}
    ./install.sh                    # dari repo lokal
    ./install.sh --release --prefix ~/.local
    curl -fsSL .../install.sh | bash -s -- --release

  Setelah selesai, jalankan: ${GREEN}priv${RESET}
EOF
}

# ────────────────────────────── Argumen ──────────────────────────────
while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) PREFIX="${2:?--prefix butuh argumen}"; shift 2 ;;
        --no-build) BUILD=0; shift ;;
        --no-mcp) INSTALL_MCP=0; shift ;;
        --config) CONFIG_FILE="${2:?--config butuh argumen}"; shift 2 ;;
        --release) MODE=release; shift ;;
        --tag) TAG="${2:?--tag butuh argumen}"; MODE=release; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) err "Opsi tidak dikenal: $1"; usage >&2; exit 1 ;;
    esac
done
[ -n "${PRIV_VERSION:-}" ] && { TAG="$PRIV_VERSION"; MODE=release; }

# ────────────────────────────── Deteksi platform ──────────────────────────────
detect_target() {
    local os arch o
    o="$(uname -o 2>/dev/null || true)"
    if [ -n "${PREFIX:-}" ] && [[ "$PREFIX" == *com.termux* ]] || [ "$o" = "Android" ]; then
        os="android"
    else
        case "$(uname -s)" in
            Linux)  os="linux" ;;
            Darwin) os="darwin" ;;
            *) err "OS tidak didukung: $(uname -s)"; exit 1 ;;
        esac
    fi
    arch="$(uname -m)"
    case "$os:$arch" in
        android:aarch64|android:arm64) echo "aarch64-linux-android" ;;
        linux:x86_64|linux:amd64)     echo "x86_64-unknown-linux-gnu" ;;
        linux:aarch64|linux:arm64)    echo "aarch64-unknown-linux-gnu" ;;
        darwin:arm64)                  echo "aarch64-apple-darwin" ;;
        darwin:x86_64)                 echo "x86_64-apple-darwin" ;;
        *) err "Arsitektur tidak didukung: $arch ($os)"; exit 1 ;;
    esac
}

# ────────────────────────────── Mulai ──────────────────────────────
banner

TARGET="$(detect_target)"
case "$TARGET" in
    aarch64-linux-android) PLATFORM_LABEL="Android / Termux (aarch64)" ;;
    x86_64-unknown-linux-gnu) PLATFORM_LABEL="Linux x86_64" ;;
    aarch64-unknown-linux-gnu) PLATFORM_LABEL="Linux arm64" ;;
    x86_64-apple-darwin) PLATFORM_LABEL="macOS Intel" ;;
    aarch64-apple-darwin) PLATFORM_LABEL="macOS Apple Silicon" ;;
    *) PLATFORM_LABEL="$TARGET" ;;
esac
detail "Platform  : $PLATFORM_LABEL"
detail "Target    : $TARGET"

# Mode otomatis: dalam repo → source, di luar repo → release.
if [ "$MODE" = "auto" ]; then
    if [ -f "$SCRIPT_DIR/Cargo.toml" ] && [ -d "$SCRIPT_DIR/src" ]; then
        MODE="source"
    else
        MODE="release"
    fi
fi
case "$MODE" in
    source)
        [ "$BUILD" -eq 1 ] && detail "Sumber    : build lokal (cargo)" || detail "Sumber    : binary lokal"
        ;;
    release)
        detail "Sumber    : GitHub Release ($REPO)" ;;
esac

# Prefix & lokasi binary
if [ -z "$PREFIX" ]; then
    if [ -w /usr/local/bin ] || [ -w /usr/local ]; then
        PREFIX="/usr/local"
    else
        PREFIX="$HOME/.local"
    fi
fi
BIN_DIR="$PREFIX/bin"
PRIV_BIN="$BIN_DIR/priv"

SUDO=""
if ! mkdir -p "$BIN_DIR" 2>/dev/null || [ ! -w "$BIN_DIR" ]; then
    if command -v sudo >/dev/null 2>&1; then
        SUDO="sudo"
        sudo mkdir -p "$BIN_DIR"
    else
        err "Tidak punya izin menulis ke $BIN_DIR dan sudo tidak tersedia."
        exit 1
    fi
fi

TOTAL_STEPS=5
STEP=0
next_step() { STEP=$((STEP + 1)); step "$STEP" "$TOTAL_STEPS" "$1"; }

SRC_BIN=""
DOWNLOAD_DIR=""

# dipanggil di dalam subshell spinner; hasil ditulis ke file di TMP_WORK
download_release() {
    local token="" auth_args=()
    token="${GITHUB_TOKEN:-${GH_TOKEN:-}}"
    if [ -z "$token" ] && command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
        token="$(gh auth token 2>/dev/null || true)"
    fi
    [ -n "$token" ] && auth_args=(-H "Authorization: Bearer $token")

    local tag="$TAG"
    if [ -z "$tag" ]; then
        tag="$(curl -fsSL ${auth_args[@]+"${auth_args[@]}"} "https://api.github.com/repos/$REPO/releases/latest" \
            | sed -n 's/.*"tag_name":[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
        if [ -z "$tag" ]; then
            if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
                tag="$(gh release view -R "$REPO" --json tagName --jq .tagName 2>/dev/null || true)"
            fi
        fi
        [ -n "$tag" ] || { err "Tidak bisa menentukan rilis terbaru. Pakai --tag <tag>."; return 1; }
    fi
    echo "$tag" > "$TMP_WORK/.tag"

    local asset="priv-${tag}-${TARGET}.tar.gz"
    local url="https://github.com/$REPO/releases/download/$tag/$asset"

    if curl -fsSL ${auth_args[@]+"${auth_args[@]}"} -o "$TMP_WORK/$asset" "$url" 2>/dev/null; then
        curl -fsSL ${auth_args[@]+"${auth_args[@]}"} -o "$TMP_WORK/SHA256SUMS" \
            "https://github.com/$REPO/releases/download/$tag/SHA256SUMS" 2>/dev/null || true
    elif command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
        gh release download "$tag" -R "$REPO" -D "$TMP_WORK" -p "$asset" -p "SHA256SUMS" >/dev/null 2>&1
    else
        err "Gagal mengunduh $asset"
        err "Repo $REPO bersifat privat — login dengan 'gh auth login' atau set GITHUB_TOKEN."
        return 1
    fi

    if [ -s "$TMP_WORK/SHA256SUMS" ] && command -v sha256sum >/dev/null 2>&1; then
        if grep -q " $asset\$" "$TMP_WORK/SHA256SUMS"; then
            (cd "$TMP_WORK" && grep " $asset\$" SHA256SUMS | sha256sum -c - >/dev/null 2>&1) \
                || { err "Checksum SHA256 tidak cocok untuk $asset!"; return 1; }
        fi
    fi

    tar -xzf "$TMP_WORK/$asset" -C "$TMP_WORK"
    local extracted="$TMP_WORK/priv-${tag}-${TARGET}/priv"
    if [ ! -x "$extracted" ]; then
        extracted="$(find "$TMP_WORK" -type f -name priv -perm -u+x 2>/dev/null | head -n 1 || true)"
    fi
    [ -n "$extracted" ] && [ -x "$extracted" ] || { err "Binary priv tidak ditemukan di arsip."; return 1; }
    echo "$extracted" > "$TMP_WORK/.src_bin"
    return 0
}

# ── 1/5: Ambil / build binary ──
next_step "Menyiapkan binary $PROJECT"
if [ "$MODE" = "release" ]; then
    TMP_WORK="$(mktemp -d "${TMPDIR:-/tmp}/priv-install.XXXXXX")"
    DOWNLOAD_DIR="$TMP_WORK"
    run_spin "Mengunduh rilis $PROJECT ${TAG:-terbaru} ($TARGET)" download_release
    TAG="$(cat "$TMP_WORK/.tag" 2>/dev/null || echo "$TAG")"
    SRC_BIN="$(cat "$TMP_WORK/.src_bin" 2>/dev/null || true)"
    [ -n "$SRC_BIN" ] && [ -x "$SRC_BIN" ] || { err "Binary hasil unduhan tidak ditemukan."; exit 1; }
    detail "Rilis     : ${TAG}"
else
    if [ "$BUILD" -eq 1 ]; then
        command -v cargo >/dev/null 2>&1 || { err "cargo tidak ditemukan. Install Rust dulu atau jalankan dengan --release."; exit 1; }
        run_spin "Membangun release $PROJECT (cargo build --release)" \
            bash -c "cd '$SCRIPT_DIR' && cargo build --release"
    else
        ok "Memakai binary lokal (--no-build)"
    fi
    SRC_BIN="$SCRIPT_DIR/target/release/priv"
    if [ ! -x "$SRC_BIN" ]; then
        err "Binary tidak ditemukan di $SRC_BIN"
        err "Jalankan build dulu atau gunakan --release."
        exit 1
    fi
fi

# ── 2/5: Pasang private-mcp (opsional) ──
next_step "Memeriksa tool MCP (private-mcp)"
MCP_DEST=""
MCP_INSTALLED=0
if [ "$INSTALL_MCP" -eq 1 ]; then
    for cand in \
        "${PRIVATE_MCP_BIN:-}" \
        "$SCRIPT_DIR/../private-mcp/target/release/private-mcp" \
        "$(command -v private-mcp 2>/dev/null || true)"
    do
        if [ -n "$cand" ] && [ -x "$cand" ] && [ "$cand" != "$BIN_DIR/private-mcp" ]; then
            run_spin "Memasang private-mcp ke $BIN_DIR/private-mcp" \
                bash -c "$SUDO install -m 0755 '$cand' '$BIN_DIR/private-mcp'"
            MCP_DEST="$BIN_DIR/private-mcp"
            MCP_INSTALLED=1
            break
        fi
    done
    if [ -z "$MCP_DEST" ] && [ -x "$BIN_DIR/private-mcp" ]; then
        MCP_DEST="$BIN_DIR/private-mcp"
        MCP_INSTALLED=1
        ok "private-mcp sudah terpasang di $MCP_DEST"
    fi
    [ -z "$MCP_DEST" ] && warn "private-mcp tidak ditemukan — tool MCP nonaktif (aplikasi tetap jalan)"
else
    ok "Pemasangan private-mcp dilewati (--no-mcp)"
fi

# ── 3/5: Pasang binary priv ──
next_step "Memasang $PROJECT ke $BIN_DIR"
run_spin "Menyalin binary ke $PRIV_BIN" \
    bash -c "$SUDO install -m 0755 '$SRC_BIN' '$PRIV_BIN'"
if command -v "$PRIV_BIN" >/dev/null 2>&1 || [ -x "$PRIV_BIN" ]; then
    detail "Binary    : $PRIV_BIN"
fi

# ── 4/5: Siapkan config ──
next_step "Menyiapkan konfigurasi"
if [ -f "$CONFIG_FILE" ]; then
    ok "Config sudah ada — dibiarkan apa adanya"
    detail "Config    : $CONFIG_FILE"
else
    mkdir -p "$CONFIG_DIR"
    WORKSPACE="$HOME"
    [ -d "$HOME/Desktop/projects" ] && WORKSPACE="$HOME/Desktop/projects"
    if [ -z "$MCP_DEST" ] && [ -x "$SCRIPT_DIR/../private-mcp/target/release/private-mcp" ]; then
        MCP_DEST="$SCRIPT_DIR/../private-mcp/target/release/private-mcp"
    fi
    [ -z "$MCP_DEST" ] && MCP_DEST="private-mcp"

    EXAMPLE=""
    for cand in \
        "$DOWNLOAD_DIR/priv-${TAG}-${TARGET}/config.example.json" \
        "$SCRIPT_DIR/config.example.json" \
        "$(find "${TMP_WORK:-/nonexistent}" -name config.example.json 2>/dev/null | head -n 1 || true)"
    do
        if [ -n "$cand" ] && [ -f "$cand" ]; then EXAMPLE="$cand"; break; fi
    done

    if [ -n "$EXAMPLE" ]; then
        sed \
            -e "s|__WORKSPACE__|$WORKSPACE|g" \
            -e "s|__MCP_BIN__|$MCP_DEST|g" \
            "$EXAMPLE" > "$CONFIG_FILE"
        chmod 600 "$CONFIG_FILE" 2>/dev/null || true
        ok "Config awal dibuat"
        detail "Config    : $CONFIG_FILE"
        detail "Edit untuk mengisi provider, API key, dan model."
    else
        warn "Template config tidak ditemukan — buat manual di $CONFIG_FILE"
    fi
fi

# ── 5/5: Cek PATH ──
next_step "Memeriksa PATH"
PATH_OK=0
case ":$PATH:" in
    *":$BIN_DIR:"*) PATH_OK=1 ;;
esac
if [ "$PATH_OK" -eq 1 ]; then
    ok "$BIN_DIR sudah ada di PATH"
else
    warn "$BIN_DIR belum ada di PATH"
    SHELL_RC=""
    case "${SHELL:-}" in
        *zsh)  SHELL_RC="$HOME/.zshrc" ;;
        *bash) SHELL_RC="$HOME/.bashrc" ;;
        *fish) SHELL_RC="$HOME/.config/fish/config.fish" ;;
    esac
    if [ -n "$SHELL_RC" ]; then
        if [ "${SHELL:-}" = *fish ]; then
            LINE="set -gx PATH \"$BIN_DIR\" \$PATH"
        else
            LINE="export PATH=\"$BIN_DIR:\$PATH\""
        fi
        detail "Tambahkan baris ini ke $SHELL_RC:"
        printf '    %s%s%s\n' "$GREEN" "$LINE" "$RESET"
    else
        detail "Tambahkan $BIN_DIR ke PATH kamu."
    fi
fi

# ────────────────────────────── Ringkasan ──────────────────────────────
srow() {
    local text="$1" w=44 chars pad
    chars=${#text}
    if [ "$chars" -gt "$w" ]; then
        text="${text:0:$((w - 1))}…"
        chars=$w
    fi
    pad=$((w - chars))
    printf '  %s│%s  %s%s%s%*s  %s│%s\n' "$GREEN" "$RESET" "$WHITE" "$text" "$RESET" "$pad" "" "$GREEN" "$RESET"
}
ssep() {
    printf '  %s├────────────────────────────────────────────────┤%s\n' "$GREEN" "$RESET"
}
print_summary() {
    local vlabel="${TAG:-(build lokal)}"
    printf '\n'
    printf '  %s╭────────────────────────────────────────────────╮%s\n' "$GREEN" "$RESET"
    printf '  %s│%s  %sInstalasi selesai!%s%*s  %s│%s\n' "$GREEN" "$RESET" "$BOLD" "$RESET" 26 "" "$GREEN" "$RESET"
    ssep
    srow "Binary : $PRIV_BIN"
    srow "Versi  : $vlabel"
    srow "Config : $CONFIG_FILE"
    if [ "${MCP_INSTALLED:-0}" -eq 1 ]; then
        srow "MCP    : $MCP_DEST"
    else
        srow "MCP    : (tidak terpasang — tool nonaktif)"
    fi
    ssep
    if [ "$PATH_OK" -eq 1 ]; then
        srow "➜ Jalankan : priv"
    else
        srow "➜ Jalankan : $PRIV_BIN"
        srow "  (setelah PATH diperbarui)"
    fi
    srow "➜ Edit config API key lalu mulai chat."
    printf '  %s╰────────────────────────────────────────────────╯%s\n' "$GREEN" "$RESET"
    printf '\n'
}
print_summary

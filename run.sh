#!/usr/bin/env bash
# One command for everything. Run ./run.sh help
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$HERE"
WORKERS="${WORKERS:-14}"
NET="${NET:-$HERE/nnue/lichess.nnue}"
die() { echo "error: $*" >&2; exit 1; }

usage() {
  cat <<'HELP'
./run.sh setup                  install and build fastchess (once)
./run.sh build                  build Halberd
./run.sh stockfish [levels...]  test vs Stockfish with NNUE (default 2800 2900 3000 3100 3190)
./run.sh summary                show Stockfish results again
./run.sh trial                  2 Lichess games, to check the bot works
./run.sh lichess [games]        Halberd vs Lichess AI (default 20 games)
./run.sh compare [games]        Halberd, then Gossan, vs Lichess AI (default 20 each)

Optional settings, put in front of a command:
  WORKERS=14   Stockfish games at once      GAMES=50   games per Stockfish level
  LEVEL=8      Lichess AI level             TC=180+2   Lichess clock
  GOSSAN=path  folder of your old engine    NET=path   network file
HELP
}

build() { cargo build --release; }

setup() {
  command -v make >/dev/null || die "install build tools first: sudo apt install build-essential"
  [ -d "$HOME/fastchess" ] || git clone https://github.com/Disservin/fastchess.git "$HOME/fastchess"
  make -C "$HOME/fastchess" -j
}

summary() {
  mkdir -p results
  for log in results/sf*.log; do
    [ -f "$log" ] || { echo "no results yet"; return; }
    L="${log#results/sf}"; L="${L%.log}"
    line=$({ grep 'Games:' "$log" || true; } | tail -1 |
      sed -E 's/.*Wins: ([0-9]+), Losses: ([0-9]+), Draws: ([0-9]+).*\(([0-9.]+) %\).*/\1W, \2L, \3D, score \4%/')
    echo "Stockfish $L: ${line:-no results yet}"
  done | tee results/summary.txt
}

stockfish_test() {
  local fc="${FASTCHESS:-$HOME/fastchess/fastchess}" sf games="${GAMES:-50}" levels=("$@")
  [ -x "$fc" ] || fc="$(command -v fastchess || true)"
  [ -n "$fc" ] || die "fastchess not found: run ./run.sh setup"
  sf="$(command -v stockfish || true)"; [ -n "$sf" ] || die "Stockfish not found: sudo apt install stockfish"
  [ -f "$NET" ] || die "network not found: $NET"
  [ ${#levels[@]} -gt 0 ] || levels=(2800 2900 3000 3100 3190)
  build; mkdir -p results
  for L in "${levels[@]}"; do
    rm -f "results/sf$L.pgn" "results/sf$L.json"
    "$fc" \
      -engine cmd="$HERE/target/release/halberd" name=halberd-nnue option.EvalFile="$NET" option.UseNNUE=true \
      -engine cmd="$sf" name="sf$L" option.UCI_LimitStrength=true option.UCI_Elo="$L" \
      -each st=0.1 timemargin=50 option.Hash=64 option.Threads=1 \
      -openings file=bench/holdout.epd format=epd order=sequential \
      -rounds $((games / 2)) -games 2 -repeat -concurrency "$WORKERS" \
      -pgnout file="results/sf$L.pgn" -config outname="results/sf$L.json" | tee "results/sf$L.log"
  done
  echo; summary
}

token() {
  if [ -z "${LICHESS_TOKEN:-}" ]; then read -rs -p "Lichess token: " LICHESS_TOKEN; echo; fi
  [ -n "$LICHESS_TOKEN" ] || die "no token"
  export LICHESS_TOKEN
}

halberd_games() {  # number of games
  mkdir -p results
  CHALLENGE_AI="${LEVEL:-8}" CHALLENGE_TIME="${TC:-180+2}" GAMES="$1" NNUE_FILE="$NET" \
    THREADS=8 HASH=512 MOVE_OVERHEAD_MS=500 ./target/release/lichess | tee results/halberd-lichess.log
}

find_gossan() {
  for d in "${GOSSAN:-}" "$HERE/../RustChessEngine" "$HOME/Documents/RustChessEngine" "$HOME/RustChessEngine" \
           "$HERE/../rustchess-gui/backend/engine"; do
    [ -n "$d" ] && [ -f "$d/Cargo.toml" ] && { GOSSAN="$(cd "$d" && pwd)"; return; }
  done
  die "old engine not found. Run: GOSSAN=/path/to/it ./run.sh compare"
}

compare() {
  local games="${1:-20}"
  find_gossan; echo "old engine: $GOSSAN"
  [ -f "$NET" ] || die "network not found: $NET"
  build; (cd "$GOSSAN" && cargo build --release --bin lichess_bot)
  token
  halberd_games "$games"
  CHALLENGE_AI="${LEVEL:-8}" CHALLENGE_TIME="${TC:-180+2}" AI_GAMES="$games" AI_PARALLEL=1 NNUE_FILE="$NET" \
    ENGINE_THREADS=8 ENGINE_HASH=512 MOVE_OVERHEAD=500 PONDER=0 "$GOSSAN/target/release/lichess_bot" | tee results/gossan-lichess.log
  echo; echo "=== RESULTS ==="
  for n in halberd gossan; do echo "$n: $(grep FINAL "results/$n-lichess.log" || echo 'no final score')"; done | tee results/compare.txt
}

cmd="${1:-help}"; shift || true
case "$cmd" in
  setup) setup ;;
  build) build ;;
  stockfish) stockfish_test "$@" ;;
  summary) summary ;;
  trial) build; token; halberd_games 2 ;;
  lichess) build; token; halberd_games "${1:-20}" ;;
  compare) compare "$@" ;;
  help|-h|--help) usage ;;
  *) usage; die "unknown command: $cmd" ;;
esac

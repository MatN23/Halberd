#!/usr/bin/env bash
# One improvement round against the previous net. Resumable; nothing is deleted.
# Run from the repo root after: cargo build --release
# Needs $D/best.nnue (for Gossan's net: cp path/to/net_r3.nnue nnue/best.nnue). Extra $D/data*.bin files are used too.
set -euo pipefail
D="${D:-nnue}"; BACKUP="${BACKUP:-$HOME/nnue_backup}"; ROUND="${ROUND:-1}"
NEW_POS="${NEW_POS:-20000000}"; LABEL_NODES="${LABEL_NODES:-25000}"; MIX_HCE="${MIX_HCE:-30}"
WORKERS="${WORKERS:-18}"; TRAIN_THREADS="${TRAIN_THREADS:-8}"; MATCH_WORKERS="${MATCH_WORKERS:-8}"
HIDDEN="${HIDDEN:-256}"; VERSION="${VERSION:-1}"; EPOCHS="${EPOCHS:-25}"; BATCH="${BATCH:-16384}"
LAMBDA_A="${LAMBDA_A:-1.0}"; LAMBDA_B="${LAMBDA_B:-0.9}"; MAX_GAMES="${MAX_GAMES:-3000}"; MOVETIME="${MOVETIME:-100}"
OPENINGS="${OPENINGS:-bench/holdout.epd}"; ELO1="${ELO1:-3}"
ENGINE="$PWD/target/release/halberd"; FASTCHESS="${FASTCHESS:-fastchess}"; PYTHON="${PYTHON:-python3}"
log() { echo "[$(date '+%F %T')] $*"; }
[ -x "$ENGINE" ] || { log "build first: cargo build --release"; exit 1; }
[ -f "$D/best.nnue" ] || { log "$D/best.nnue not found"; exit 1; }
command -v "$FASTCHESS" >/dev/null || { log "fastchess not found; set FASTCHESS=/path/to/fastchess"; exit 1; }
mkdir -p "$D" "$BACKUP"

datagen() {  # NAME POSITIONS SEED net|hce
  local out="$D/$1.bin" part="$D/$1.bin.part" have=0 net=()
  [ -f "$out" ] && { log "$1: data already done"; return; }
  [ "$2" -gt 0 ] || return 0
  [ "$4" = net ] && net=(--net "$D/best.nnue")
  if [ -f "$part" ]; then
    have=$(( $(wc -c < "$part") / 100 ))
    head -c $(( have * 100 )) "$part" > "$part.tmp" && mv "$part.tmp" "$part"  # drop a torn record
  fi
  if [ "$have" -lt "$2" ]; then
    log "$1: generating $(( $2 - have )) positions ($4 labels, $LABEL_NODES nodes)"
    "$ENGINE" datagen ${net[@]+"${net[@]}"} --out "$part" --positions $(( $2 - have )) --nodes "$LABEL_NODES" --workers "$WORKERS" --seed $(( $3 + have ))
  fi
  mv "$part" "$out"
}
train() {  # NAME LAMBDA
  local out="$D/$1.nnue" init=()
  [ -f "$out" ] && { log "$1: already trained"; return; }
  [ "${WARM:-1}" = 1 ] && init=(--init "$D/best.nnue")
  "$PYTHON" tools/train.py "$D"/data*.bin --out "$out.tmp" ${init[@]+"${init[@]}"} --hidden "$HIDDEN" --version "$VERSION" \
    --epochs "$EPOCHS" --batch "$BATCH" --lambda "$2" --threads "$TRAIN_THREADS"
  mv "$out.tmp" "$out"; cp "$out" "$BACKUP/"
}
judge() {  # NAME: SPRT [0,ELO1] against the previous best
  local new="$D/$1.nnue" res="$D/$1.result" lg="$D/$1.match.log" score
  [ -f "$res" ] && { log "$1: already judged"; return; }
  "$FASTCHESS" -engine "cmd=$ENGINE" name=new "option.EvalFile=$PWD/$new" option.UseNNUE=true \
    -engine "cmd=$ENGINE" name=best "option.EvalFile=$PWD/$D/best.nnue" option.UseNNUE=true \
    -each "st=$(awk "BEGIN{print $MOVETIME/1000}")" timemargin=50 option.Hash=64 option.Threads=1 \
    -openings "file=$OPENINGS" format=epd order=random -rounds $(( MAX_GAMES / 2 )) -games 2 -repeat -concurrency "$MATCH_WORKERS" \
    -sprt elo0=0 "elo1=$ELO1" alpha=0.05 beta=0.05 -config "outname=$D/$1.match.json" \
    -pgnout "file=$D/h2h_$1.pgn" | tee "$lg"
  score=$(grep -oE 'Points: [0-9.]+ \([0-9.]+ %\)' "$lg" | tail -1 | sed -E 's/.*\(([0-9.]+) %\)/\1/')
  [ -n "$score" ] || { log "$1: match produced no score"; exit 1; }
  if grep -q 'H1 was accepted' "$lg" || { ! grep -q 'H0 was accepted' "$lg" && awk "BEGIN{exit !($score > 52.0)}"; }; then
    cp "$D/best.nnue" "$BACKUP/best_before_$1.nnue"; cp "$new" "$D/best.nnue"; echo "promoted $score%" > "$res"
  else
    echo "rejected $score%" > "$res"
  fi
  log "$1: $(cat "$res")"
}
N_HCE=$(( NEW_POS * MIX_HCE / 100 ))
datagen "data_r${ROUND}_net" $(( NEW_POS - N_HCE )) $(( 500 + ROUND )) net
datagen "data_r${ROUND}_hce" "$N_HCE" $(( 600 + ROUND )) hce
train "net_r${ROUND}a" "$LAMBDA_A"; judge "net_r${ROUND}a"
train "net_r${ROUND}b" "$LAMBDA_B"; judge "net_r${ROUND}b"
log "round $ROUND finished"

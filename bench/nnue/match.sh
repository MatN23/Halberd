#!/bin/sh
# Halberd vs baseline (NNUE): fixed 100 ms per move, no game clock. Run repeatedly; resumes from config.json.
cd "$(dirname "$0")"
F=/home/claude/fastchess/fastchess
if [ -f config.json ]; then exec timeout -s INT ${1:-285} $F -config file=config.json; fi
exec timeout -s INT ${1:-285} $F \
 -engine cmd=/home/claude/halberd/target/release/halberd name=halberd option.UseNNUE=false option.EvalFile=/home/claude/base/nnue/net_r3.nnue option.UseNNUE=true \
 -engine cmd=/home/claude/base/target/release/chess_uci name=gossan-nnue option.UseNNUE=false option.EvalFile=/home/claude/base/nnue/net_r3.nnue option.UseNNUE=true \
 -each st=0.1 timemargin=50 option.Hash=64 option.Threads=1 \
 -openings file=../holdout.epd format=epd order=sequential -rounds 100 -games 2 -repeat -concurrency 1 \
 -draw movenumber=40 movecount=8 score=10 -resign movecount=4 score=700 twosided=true \
 -sprt elo0=0 elo1=20 alpha=0.05 beta=0.05 \
 -pgnout file=vs_gossan.pgn nodes=true nps=true -recover -ratinginterval 10 -autosaveinterval 2

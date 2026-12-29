#!/bin/sh
# Halberd vs Stockfish 16 UCI_Elo levels, 50 games each. Each call advances the first unfinished level.
cd "$(dirname "$0")"; B=$PWD
for L in 2800 2900 3000 3100 3190; do
  mkdir -p sf/$L; cd $B/sf/$L
  [ -f done ] && { cd $B; continue; }
  F=/home/claude/fastchess/fastchess
  if [ -f config.json ]; then timeout -s INT 285 $F -config file=config.json >> run.log 2>&1
  else timeout -s INT 285 $F \
    -engine cmd=/home/claude/halberd/target/release/halberd name=halberd \
    -engine cmd=/usr/games/stockfish name=sf$L option.UCI_LimitStrength=true option.UCI_Elo=$L \
    -each st=0.1 timemargin=50 option.Hash=64 option.Threads=1 \
    -openings file=$B/holdout.epd format=epd order=sequential -rounds 25 -games 2 -repeat -concurrency 1 \
    -draw movenumber=40 movecount=8 score=10 -resign movecount=4 score=700 twosided=true \
    -pgnout file=games.pgn nodes=true nps=true -recover -ratinginterval 10 -autosaveinterval 2 >> run.log 2>&1
  fi
  [ $(grep -c '^\[Result ' games.pgn) -ge 50 ] && touch done
  echo level $L games $(grep -c '^\[Result ' games.pgn); grep -A6 '^Results of' run.log | tail -5
  exit
done
echo ALL DONE

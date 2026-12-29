<p align="center"><img src="assets/halberd.png" alt="Halberd: a white chess king crossed by a halberd inside a red ring" width="220"></p>

# Halberd

Rust chess engine: bitboards, magic move generation, PVS with selective search, tuned handcrafted eval, optional RCNN NNUE.

    cargo build --release && cargo test --release
    setoption name EvalFile value /path/to/net_r3.nnue
    setoption name UseNNUE value true

## Use with rustchess-gui

    cargo build --release            # in this folder
    cd /path/to/rustchess-gui/backend
    ENGINE_PATH=/path/to/halberd/target/release/halberd cargo run --release

`nnue/net_r3.nnue` in this folder is found automatically and used for full strength and the eval bar; levels use the classical eval.
Not supported (so not available in the GUI): opening book, adaptive mode, brilliancy options, loading saved calibration files.
The official image is assets/halberd.png. UCI cannot send an image to a GUI: to show it in rustchess-gui,
replace frontend/public/icon-192.png with assets/icon-192.png (and likewise any other icon sizes there).
The GUI may still label the engine "Gossan". 13 of the GUI's 18 backend tests pass; the 5 failures test the items above,
the engine name, and the two levels Halberd marks "Provisional". Levels below 1500 are uncalibrated (1320 is an estimate).

## Lichess

Needs a BOT account token (`bot:play`, `challenge:write`). Tested only against tools/mock_lichess.py.

    LICHESS_TOKEN=... CHALLENGE_AI=8 CHALLENGE_TIME=600+5 MOVE_TIME_MS=5000 ./target/release/lichess

Other variables: GAMES, NNUE_FILE, ELO, THREADS, HASH, ACCEPT=1, MOVE_OVERHEAD_MS, LICHESS_URL.

## Training (tools/train.py and train_round.sh have NOT been run yet)

    pip install torch numpy
    cp nnue/net_r3.nnue nnue/best.nnue
    ROUND=1 NEW_POS=20000 LABEL_NODES=3000 EPOCHS=2 MAX_GAMES=20 FASTCHESS=/path/to/fastchess ./tools/train_round.sh   # trial
    ROUND=2 FASTCHESS=/path/to/fastchess ./tools/train_round.sh                                                       # full

## Results (2026-12-29; 1 CPU core, 100 ms/move, 1 thread, 64 MB, paired held-out openings)

| Match | W-L-D | Score | Note |
|---|---|---|---|
| Halberd classical vs Gossan NNUE | 58-61-21 | 48.9% | 140 games, unfinished, SPRT undecided |
| Halberd NNUE vs Gossan NNUE, same net_r3 | 72-2-12 | 90.7% | 86 games counted, SPRT [0,20] accepted H1; +396 +/- 109 Elo |
| Halberd classical vs Stockfish 16 UCI_Elo 2800 | 5-40-5 | 15% | 50 games |
| ... 2900 | 4-39-7 | 15% | 50 games |
| ... 3000 | 4-41-5 | 13% | 50 games |

Mean depth / time per move, same-net match: Halberd 14.6 / 90 ms, Gossan 9.0 / 75 ms.
Gossan's built-in book stayed on. Stockfish Elo settings are not calibrated for this time control.

## Limits
- Classical weights were fitted to Stockfish 16 scores (tools/tune.py, 62k positions).
- Search margins were tuned for neither evaluation by match testing.
- No Polyglot, Syzygy or Skill Level. Copy-make instead of make/unmake.
- The training pipeline is untested. Brilliant-move test: bench/brilliant/README.md.

# Changelog

## [Unreleased]

### Added
- `voices` (feature `audio`): 短い音を 8 つまで重ねて鳴らす 波形は `Voices::new` に 1 度だけ渡し、後は番号と強さで `begin` する `Voices::fill` は出口の要る分の標本を書くだけの関数で、出口の機械が無くても試せて、確保も待ちもしない 9 つ目は残りが一番短い音と入れ替わり、合計は 0.8 を超えた所から曲げて 1 を超えない 音量は 10 ms かけて動く
- `audio_output::SoundOutput` (feature `audio_output`): 既定の出口を開き、`voices` の波形を鳴らす `play` と `set_volume` は待たない 出口が途中で抜けた事は `is_lost` で分かる ほかの error は最初の 1 つが log に出る 波形と出口の sample rate が違う時は `AudioOutputError::OtherRate` で断る (列挙に値が増えるので、`match` で全部を書いている呼び出し側は直す)
- `picture_window`: 自分で描いた RGBA の絵を窓に出す `AppCallbacks::picture_size` が大きさを返すと、`run_windowed` は組み込みの mesh の代わりに `AppCallbacks::picture` の絵 (`Picture::New` / `Same` / `Failed`) を出す 絵の byte は窓の画像の byte と同じで、窓に入る最大の整数倍で中央に置き、余りは黒 絵より小さい窓では縦横の比を保って縮める 窓は画面に入る最大の整数倍で始まる (`WindowConfig` の大きさは使わない) mouse の位置・button・wheel が絵の画素の座標で `EngineContext::input` に届く 1 frame に届くのは key か button の押し 1 回か wheel の 1 段までで、続きは次の frame に来た順で届く (押し続けた key の繰り返しは捨て、focus を失うと押していた物を全部離す) 窓に画像が無い frame でも新しい絵は GPU に渡り、隠れた窓は 100 ms ごとに進む log の target `alice_game_engine::frame` (debug) に、画像を待った時間と写した時間を 1 frame 1 行で出す 試験 `tests/picture_window.rs` 19 本 (窓の画像の全 byte を shader を使わずに並べた絵と、4 つの format × 7 つの大きさで比べる) と `app` の単体試験、変異 42 件 (`scripts/picture_window_mutants.py`)
- `save_file` (標準 library だけ): program が次に開くまで残す file `data_dir` が OS の置き場 (macOS / Windows / Linux) を返し、`SaveDir::open` が folder を作って錠を取り (もう 1 つの program には `OpenError::InUse`、錠は `SaveDir` を手放した時に返り、子の process を始めている途中でも残らない program がどう終わっても OS が返す)、`SaveDir::replace` が一時 file に書く → sync → rename → folder の sync の順で置き換える どこで止まっても、残るのは前の中身か新しい中身のどちらか丸ごと `replace_watched` は各段の前で止められるので、途中で止まった時を試験できる `read` は大きさの上限つきで読む 試験 `tests/save_file.rs` 8 本 (4 つの段 × 前の file の有無で止める、書き続ける program を 50 回 kill する) と単体 2 本、変異 21 件 (`scripts/save_file_mutants.py`) 電源が落ちた時の sync の効きは試験していない
- `AppCallbacks::exiting`: program が終わる時に 1 度だけ呼ぶ (窓を閉じた時、OS の終了の指示、失敗) `init` を呼んでいなければ呼ばない macOS の終了の指示では `run_windowed` から戻らないので、終わらせておく仕事はここに書く 既定は何もしない 変異 3 件を `scripts/picture_window_mutants.py` に足した
- `AppCallbacks::escape_closes`: `false` を返すと Escape で窓が閉じない (既定は今までどおり閉じる)
- `font_text` (feature `font`): TrueType / OpenType の字体の文字を、使う大きさの画素で直接描く `TextPlan` に見た目 (字体・大きさ・太らせる量・字間) と出しうる文を集め、`TextPlan::draw` が最初の画面の前に 1 字 1 回ずつ描き (rayon の thread で分け、結果は thread の数によらない)、`TextSheet::paint` (feature `ui`) と `TextSheet::width` は描いた物を読むだけ 画素の値は輪郭までの正確な距離から決め、間に距離の表を置かない 点で出来た字体は点を画素に合わせられる (`TextStyle::dot_pitch`) 字体に無い字は `draw` が、集めていない字は `paint` が理由つきで断り、空白のまま出さない 試験 `tests/font_text.rs` 12 本 (期待する画素は試験の字体を作った形から別に計算) + doc 1 本、変異 30 件 (`scripts/font_text_mutants.py`)
- feature `font` の依存: `alice-font` を 0.12.1 (feature `sfnt` つき) に上げ、`alice-det-math` を足した
- `src/det_math_pins.rs` (feature `font`): この crate が呼ぶ `alice-det-math` の 6 関数 (`atan2_64` / `cos64` / `floor64` / `max64` / `min64` / `sin64`) と、記録した時の識別子 `alice-det-math` 側で計算が変わると build が止まるので、`font_text` の画素が黙って変わらない CI の `scripts/det_math_pins.sh` が、`src/` の呼び出しと一覧を ALICE-Law の検査で突き合わせ、一覧に無い呼び出し・呼んでいない行・読めた呼び出しが 0 件の時に fail する
- `ui_canvas` (feature `ui`): 画面の 2D の部分を CPU で RGBA8 の絵に塗る `UiCanvas` 四角 (`fill`)・内側の縁 (`border`)・右上がりの斜め縞 (`stripes`)・整数倍と左右反転のできる絵 (`image`) を整数の画素の位置に置き、絵の外に出た分は切る 重ね方は Porter と Duff の over (まっすぐな alpha、割り算 1 回、半分は切り上げ) で、1 回の呼び出しは 1 画素を 1 度しか塗らない (半透明の縁の角が濃くならない) 計算は整数だけなので、どの機械でも同じ bytes になる 透明な絵に塗って、描いた場面の上に後から重ねられる feature `font` があれば `LineImage` も置ける (画素の数が大きさと合わない物は断る) 試験 `tests/ui_canvas.rs` 11 本 (重ね方は元の alpha と下の alpha の全 65536 組 × 色 16 組を定義の分数の不等式と比べ、形は全画素を別の判定と比べる) + doc 1 本、変異 33 件 (`scripts/ui_canvas_mutants.py`)
- `text_atlas::GlyphAtlas::line_image` (feature `font`): 1 行の文字を RGBA の画像に描く (文字の所は指定の色、他は透明) `layout` の四角に画素の中心が入り、その位置に最も近い field の標本が輪郭の値 (128) 以上なら塗る 試験 `tests/text_line_image.rs` は全画素を ALICE-Font の field から数えた値と比べ、変異 8 件 (上下・左右の反転、しきい値、原点、大きさの検査、上限、画素の中心、何も塗らない行) は `scripts/text_atlas_mutants.py` で赤になる `AtlasError::BadSize` と `TooLarge` (一辺が `MAX_LINE_SIDE` = 16384 画素を超える画像、画素を確保する前に断る) を足した (列挙に値が増えるので、`match` で全部を書いている呼び出し側は直す)
- `input_script`: frame ごとの入力の出来事 (key・mouse の button・pointer の位置・scroll) を 1 行 1 件のテキストに書き、`Replayer` が frame ごとに `InputState` へ流す `Recorder` は実際の入力から同じ形式を書く 数の書き方は 1 通りで、読んで書き直すと同じ bytes になる 読めない行は行番号つきの `ScriptError::Line`、frame が戻ると `FrameBack`、出来事が無いと `Empty`、最初の `begin` の前の `record` は `NotBegun` (既定の frame に入れない) 試験 `tests/input_script.rs` (記録した入力を再生して frame ごとの状態が一致、全 64 key と 3 button の名前)、変異 `scripts/input_script_mutants.py` (HEAD の別の checkout で変異させ、手元の tree は変えない)
- feature `font`: `text_atlas::GlyphAtlas` は ALICE-Font の字形の法則から字ごとの距離を 1 枚の 8 bit の画像に並べる (font file も字の画像も持たない) byte は ALICE-Font の `coverage_edge_value` (輪郭 128、内側ほど大) を 255 段に丸めたもの、行は上から `layout` は字の advance と箱から 1 行の四角と atlas の uv を返す ALICE-Font に字が無い時は `GlyphMissing(字)` で、他の字で埋めない 試験 7 本 + doc 1 本、変異 15 本、uv は半 texel 内側 (ALICE-Font の generate が箱の縁に標本を置くため) (`scripts/text_atlas_mutants.py`)
- feature `gpu`: `gpu::dispatch_compute_once(device, queue, …)` は window を持たない device と queue で compute を 1 回走らせて読み戻す `GpuContext::dispatch_compute_once` はこの関数を呼ぶだけになった `templates/gpu_compute_demo.rs` はこれを使う 試験 `tests/dispatch_compute_once.rs` (shader が書く `3 i + 1` の 64 語が返る、dispatch 0 では作った時の 0 が返る、読み戻し無しは空) を lavapipe の CI で回す

### Changed
- **動作の変更 (窓を使う全部の program)**: 数字の key が届く `window::map_key` は `Digit0`〜`Digit9` と `Numpad0`〜`Numpad9` を `Key::Num0`〜`Num9` にする (今までは捨てていた)
- **動作の変更 (窓を使う全部の program)**: `run_windowed` は、窓・surface・GPU を用意できない時に panic せず `Err` を返す (`init` も `update` も呼ばない) 途中で窓の画像が得られなくなった時と、engine が error で止まった時 (`Engine::error`) も、窓を閉じて `Err` を返す (今までは前者は `Ok`、後者は止まったまま窓が残った)
- **動作の変更**: `ui::Rect::contains` は左と上の縁を含み、右と下の縁を含まない (今までは 4 辺とも含んだ) 整数の画素に置いた四角は覆う画素とちょうど同じ点だけを含み、隣り合う四角の境の点は片方だけに入る 幅か高さが 0 の四角は何も含まない `UiContext::hit_test` も同じ 右端か下端ちょうどの点が当たる事に頼る呼び出しは、四角を 1 広げる 試験 2 本 (4 辺・角・画素の数・境)、変異 5 件 (`scripts/ui_rect_mutants.py`)
- **破壊的変更 (0.9.0)**: 依存 `wgpu` / `naga` を 25 から 31 (wgpu 31.0.1) に上げる wgpu の型を受け渡す API (`GpuContext`・`vrm_render`・`scene_image` など) は wgpu 31 の型になる
- `scene_image`: 壊した (`destroy`) device での呼び出しは `SceneImageError::Device` を返す wgpu 31 は destroy の後の poll で初めて device を失ったことを知らせ、無効な device での資源の作成は error を出さないので、各呼び出しの前と後に待たずに poll する (`gpu_wait::poll_due`) 試験は、呼ぶ前に壊した device では処理が走らないこと、処理の中で壊した device ではその呼び出しが error になることを確かめ、前と後の poll をそれぞれ外す変異 (`scripts/scene_image_mutants.py`、変異は 16 件) で赤になる
- `scene_image` の変異 16 件は CI で 4 つの job に分けて走らせる (1 つの job では 60 分の上限に 54 分かかっていた) 変異の置き場所で分け、各変異はちょうど 1 つの job に入る 最後の job は、4 つの結果の file が 1 つずつそろい (同じ番号の file が 2 つある時、1 行目が `SHARD i/4` でない file がある時は通さない)、どれも最後まで書かれ (時間切れで切れていない)、16 件がそれぞれ 1 回だけ現れて全部 red の時だけ通す 比べた件数 0 も通さない (`scripts/scene_image_mutants.py --shard` / `--count`、試験 `scripts/test_scene_image_mutants.py`: 分け方 5 通り、1 件落とした分け方、file の欠け・途中で切れた file・2 回現れる変異・同じ番号の 2 つ目の file (先でも後でも)・1 行目の読めない file や別の N の file・red でない判定・一覧に無い名前・0 件を拒むこと)
- **破壊的変更 (0.9.0)**: `physics3d::PhysicsWorld::step_fixed` は `Result<(), GameEngineError>`、`update` は `Result<u32, GameEngineError>` を返す ALICE-Physics が拒否・中断した step は `GameEngineError::PhysicsStep` (`StepError` を持つ)、ALICE-Physics が overflow の印を立てた step (積分で速度と step 幅の積が `Fix128` の範囲を出た場合) は `GameEngineError::PhysicsOverflow` で呼び手に届く 位置の和が範囲を出る場合は ALICE-Physics がまだ印を立てず (速度が 0 になり位置が止まる)、この crate も検出しない 範囲外は ALICE-Physics の step が `Ok` を返したまま world の overflow の印だけが立つので、この crate が印を読んで error にする その step の結果は world に残り、以後の step は走らずに同じ error を返す (力は消費しない) `update` は最初の error で止まり、残りの時間を捨てる 移行は呼び出しに `?` (または `expect`) を足すだけ
- `Engine::frame` は上の error で engine を止める その frame は利用者の `update` の前で終わり、`false` を返し、理由は新しい `Engine::error` で読める (`init` で消える) MCP の `physics_step` は error の応答 (code -32000) を返す 試験 `tests/physics_step_refused.rs` は ALICE-Physics 自身が使う範囲外の場面 (重力 −2³⁰、step 2²⁰ s)、`mcp` の単体試験は初速 8e18 m/s・step 2 s の 1 体 (最初の step で速度と step 幅の積が約 1.6e19 > 2⁶³) で、最初の step が error になること、以後の step で位置と速度が bit で変わらないこと、engine が利用者の `update` なしで止まること、MCP が成功を返さないことを確かめる 変異 6 件 (Result を捨てる 3 か所、印の検査を外す 3 通り) は全件 red
- 依存: `alice-physics` の要求を `>=4, <6` から `>=4, <7` に広げ、lock を ALICE-Physics main の 6.0.0 (b909a796) に移す lock の変更は alice-physics と alice-physics-core の 2 package だけ 6.0 で `collide_point_sdf_field` と `sphere_trace_sdf_field` が壁を持つ場を拒否する (`WalledFieldRefusal`) ようになったので、下の API の変更を伴う
- **破壊的変更 (0.8.0)**: `collision::mesh_vs_sdf` は `Result<Vec<HybridContact>, GameEngineError>`、`physics3d::sdf_ccd` は `Result<Option<CcdHit>, GameEngineError>` を返す 壁を持つ場の拒否は `GameEngineError::WalledField` で呼び手に届き、「接触なし」「衝突なし」には読み替えない 閉包で渡す場は壁を持たないので、移行は呼び出しに `?` (または `expect`) を足すだけ `GameEngineError` は `Eq` を外し (`PartialEq` のみ、拒否が `f32` の clearance を持つため)、`#[non_exhaustive]` にした (`WalledField` は physics feature の時だけあるので、外の match は `_` の腕を持つ)
- 追加: `collision::mesh_vs_sdf_field` と `physics3d::sdf_ccd_field` (壁を宣言できる `SdfQuery` の場を取る) と、`physics3d` からの `SdfQuery` / `WalledFieldRefusal` の再公開 試験 `tests/walled_field.rs`: clearance 0 の場は両方で `Err`、ccd の半径が clearance を超えると `Err`、壁のない場は 0.7.0 の試験の値と許容差の中で一致し、閉包の入口とは bit で一致 変異 4 件 (`scripts/walled_field_mutants.py`、拒否を None に読み替える / clearance を無視する、各入口) は全件 red、physics の CI で回す

### Security
- 依存: `winit` を default feature なしにし、`wayland-csd-adwaita` を `wayland-csd-adwaita-notitle` に替える Linux の Wayland で窓枠 (CSD) の題名の文字だけが描かれなくなり、`ab_glyph` / `ttf-parser` (RUSTSEC-2026-0192、保守終了) が依存から外れる 他の feature (`rwh_06` / `x11` / `wayland` / `wayland-dlopen`) は既定と同じ、lock は 4 package の削除だけ
- serde_json を 1.0.157 へ (RUSTSEC-2026-0649 / 0650 / 0659、Cargo.lock、他の依存は動かしていない)
- serde / serde_core / serde_derive を 1.0.229 から 1.0.230 へ (1.0.229 が取り下げられた、Cargo.lock、他の依存は動かしていない)
- `scripts/lock_audit.py` + `.github/workflows/lock-audit.yml`: 追跡している全 Cargo.lock を cargo audit で読み、脆弱性と unmaintained / unsound の通知で fail する (main / ci/ の push と週 1 回) 受け入れは `.cargo/audit.toml` に期限と理由を書いた行だけ: RUSTSEC-2024-0436 (paste 1.0.15、修正版なし、metal 経由) を 2027-03-09 まで 検査器は ALICE-Law の表の bytes (lock を名指しする受け入れ `# in <Cargo.lock> until <日付>:` / `# in <Cargo.lock> permanent:` を読む版)

### 修正

- `ToonRenderer` と `DepthSpriteRenderer`: 頂点などの buffer を作れない時 (device の上限を超える大きさ・memory 不足・消失した device)、error scope に届く前に `create_buffer_init` の中で panic していた buffer を queue から書く形に替え、device の error として届く 試験: 上限 64 KiB の device で、収まる数と 1 つ多い数を描く

### 追加

- `scene_image::SceneImageRenderer` (feature `gpu`): 画面の外に 1 枚の絵を描く入口 部品 (`ToonPart`)・立った板絵 (`Sprite3D`)・先に上げた絵の番号・camera (`SceneCamera`) を渡すと、RGBA の行と、描画と読み戻しの時間を返す 1 pixel 4 sample、色は渡した値のまま (sRGB の変換なし)、行列は camera から作るので部品の `view_proj` は使わない 呼ぶ側は wgpu の型を持たない device の error (validation・memory 不足) は panic でなく `SceneImageError::Device` で返る 消失が報告された後の呼び出しは device に触れず同じ error を返す (消失を driver が報告したその呼び出しは wgpu 25 の中で panic か停止に、待ちの中の memory 不足は panic になり得るので対象外) 試験 `tests/scene_image.rs` は行列を使わない f64 の ray caster と pixel を比べる: 1 つの device で続けて 423 枚 (部品 3〜7、板絵 0〜12、最初は絵 0 枚)、行の詰め物が要る幅、縁の混色、違う盤の絵を拒否すること、退化した camera 変異 14 件は `scripts/scene_image_mutants.py`、関係する file が変わった時に CI で回す
- `SceneImageRenderer::adapter`: 描いている adapter の名前と、描くのが hardware か software か、driver が言わないか (`SceneAdapter`、`SceneAdapterKind`) 計測や試験の記録に、どの機械で描いたかを残すため 試験は driver の名前 (llvmpipe など) から出した答えと比べる
- 上の読み戻しは、GPU の書き込みと CPU の読みの依存を wgpu の `transition_resources` (状態 `MAP_READ`) で記録する (wgpu は map の時に記録しない、gfx-rs/wgpu#9306) 読み戻す全 buffer で `gpu_wait::before_host_read` を呼び、試験 `tests/host_read_barrier.rs` が crate の全 `.rs` を走査して、読み戻しのたびに同じ buffer への呼び出しが submit の前にあることと、`map_async` が `gpu_wait` の中だけにあることを確かめる この barrier を外しても描画の試験は赤にならない (古い値を返す driver が要る) `ash` への依存は外した
- barrier が Vulkan の呼び出しとして出ていることは、`scripts/host_read_dump_run.sh` で `tests/scene_image.rs` を Vulkan の api_dump layer (LunarG SDK 1.4.370.0、layer の api_version 1.4.370) を通して走らせ、`scripts/host_read_dump_check.py` で確かめる 読み戻し (`vkCmdCopyImageToBuffer`) ごとに、同じ submit の中で後に dst が HOST stage / HOST_READ access の barrier があり、その後に待ちがあれば覆われたと数える 読み戻しが 0 件の記録は「未実行」で通さない 検査器は実際の記録から切り出した 4 本 (覆う / barrier なし / dst が HOST でない barrier / 読み戻しなし) と正規表現の変異 4 本で試す (`scripts/test_host_read_dump_check.py`)
  - 2026-12-18 の記録 (run `20261218T171415Z-7285`、source は a68f529、変異は before_host_read を空にした M0 と状態を COPY_SRC にした M1): 読み戻し / 覆った / 待った の件数

    | 版 | lavapipe | NVIDIA |
    |---|---|---|
    | 既定 | 427 / 427 / 427 PASS | 427 / 427 / 427 PASS |
    | M0 | 427 / 0 / 427 FAIL | 427 / 0 / 427 FAIL |
    | M1 | 427 / 0 / 427 FAIL | 427 / 0 / 427 FAIL |

    6 回とも描画の試験は 7 件すべて通った (barrier の有無を描画の試験は見分けない) 記録の sha256 は 既定 c968eb72 / a02cbd69、M0 563debee / 3b87e349、M1 0b54d174 / c45c9d8d (lavapipe / NVIDIA の順)
- `ToonRenderer::draw_parts_terms_keep_depth_into`: 3D の描画の深度 (4 sample の時は resolve 前の色も) を残して `SceneDepth` で返す `SceneDepth` は renderer を可変で借りるので、使っている間は別の描画・resize・sample の変更で深度を上書きできない (compile_fail の doc test) 既存の描画の経路は変えていない
- `sprite_render::DepthSpriteRenderer`: 同じ device で残した深度を読み、`Sprite3D` を 3D の物と深度で前後させて描く pipeline は 2 つ: cutout (alpha 0.5 未満を捨て、深度を書く) と blend (tint の alpha が 1 未満、深度を書かず、cutout の後に遠い順) 4 sample の時はこの pass が resolve する 3D 側と sample 数が違えば `SampleCountMismatch` で描かない 四隅は `billboard_corners`: 向きは平面の法線 (+Z、camera が裏なら -Z) と camera への水平の向きを `billboard_bias` で混ぜたもの 試験 `tests/depth_sprite_corners.rs` は手で出した四隅、`tests/depth_sprite_scene.rs` は透視の camera で同じ scene を CPU で rasterise したものと pixel を比べる (壁の前・後ろ・床との交差・4 sample・bias・裏からの decal・交差する blend・cutout の後ろの半透明、比べた pixel の数に下限) 変異 12 件は `scripts/depth_sprite_mutants.py` (GPU が要る) で全件 red
- `tactics_grid`: 1 行ずつ前へ進む盤 `TacticsGrid` (後ろの行が落ち、前に新しい行が入る、cell は世界の座標のまま) と、整数の地形 cost での移動範囲 `reachable` (予算以内の到達 cell、cost、親) と経路 `path` cost が同じ時の親は (y, x) が最小の隣 通れない cell は予算に依らず入らない 試験 `tests/tactics_grid_oracle.rs` は小さな盤の単純経路の総当たり、単位 cost の BFS、親の規則つきの Bellman-Ford と比べる (比べた cell の数に下限) 親の列が途切れた時 `path` は panic せず `TacticsGridError::ParentNotReached` を返す (`reachable` が作る親では起きないことを、無作為な盤の全ての到達 cell で確かめる) `TacticsGridError` は `#[non_exhaustive]` (外の match は `_` の腕を持つ)
- `humanoid_muscle`: Unity Humanoid の muscle 値 (`.anim` の値) を人型の骨の回転に変える `muscle_rotations` と、骨の local 回転への `local_rotation` 角度は HumanTrait の既定の上下限に比例、twist の筋は自分の骨と子の骨に半分ずつ、骨ごとに swing (2 軸を 1 つの回転に) × twist × 中立の回転 軸と中立の回転は rest の骨の向きから作る枠で定数で、2 体で合わせた定数を別の 1 体で判定した (首・頭 ≤ 4.7°、肩 ≤ 2.4°、腕 ≤ 2.8°、脚 ≤ 3.0°、足 ≤ 0.9°) 背骨の列と手はこの枠で合わなかったので、その rig で測った軸を入力に取り、無ければ `MissingMeasuredAxis` で拒否する 指・足指は対象外で、値があれば `Uncovered` 試験 `tests/humanoid_muscle_oracle.rs` は Unity 6000.6.3f1 で測った Seed-san (VirtualCast, Inc.、VRM Public License 1.0) の全身 7 姿勢と骨の群ごとの許容で比べる (126 本、0 本は fail)
- `field2d`: 値の場 `Field` (格子に `peak (1 - r²/R²)²` の塊を足す `splat`、行列で運ばれた楕円の塊 `splat_affine`、bytes への量子化) と、描画と同じ規則の `sample` (線形補間) と `coverage` (level で半分、幅 soft の傾斜) 塊 1 つは半径 `R sqrt(1 - sqrt(level / peak))` の内側が塗られ、2 つは間の和が level に届くと繋がる 試験は閉形式の円の面積と重心、繋がる距離の両側
- `Renderer2D::field` / `field_update` / `field_draw`: 値の場を 1 つの塗りの形として描く (R8 の texture、線形補間、`field2d::coverage` と同じ式の shader) `tests/wasm2d.rs` が実ブラウザで描いた円の面積と重心を閉形式と比べる

### Changed
- 依存: alice-physics の要求を `">=4, <6"` の範囲にする (lock は動かさない、build される版は変わらない) 4 と 5 の違いはこの crate が使わない型だけで、範囲にすると同じ git の取得元を使う他の crate と要求が食い違わない
- build: `Cargo.lock` を追跡する git の main から取る依存は lock の rev で固定される (追跡していなかった間は CI が run のたびに解決し、依存先の main が要求の外の版に進むとこの repository の変更と関係なく build が止まった)
- CI: `scripts/wasm2d_browser_env.sh` は入っている Chrome と同じ build (major.minor.build) の chromedriver を取る 同じ版の chromedriver が Chrome for Testing に無い patch があり (Chrome 159.0.8154.58)、取得が 404 で止まっていた
- CI: `tests/wasm2d.rs` を Chrome for Testing 159.0.8154.107 に固定し、software の WebGL を明示して走らせる Chrome 159 は GPU の無い機械で software の WebGL へ自動で切り替えず、WebGL2 の context が作れないので描画の試験 7 件が落ちていた 固定前は runner の image によって 158 と 159 が混ざっていた
- CI: 公開文の検査 (`scripts/public_text.sh` / `.github/workflows/public-text.yml` / `scripts/test_public_text.py`) を ALICE-Audit の版にそろえ、検査器の pin を ALICE-Law a5824065 に上げた 枝の最初の push はその push が新しく公開する commit だけを読む

## [0.7.0] - 2026-11-28

### 追加

- feature `fixtures`: `vrm::fixture::TINY_VRM` (`scripts/vrm_fixture.py` が仕様から手で並べた小さな VRM 1.0 の bytes) を他の crate の試験に出す 試験 `tests/vrm_fixture_const.rs` が script をその場で走らせた出力 (`--stdout`) と bytes で比べ、VRM として読めることを確かめる CI と preflight で feature の試験と clippy を走らせる
- `ParticleEmitter::burst(n)`: emitter の位置に最大 n 個を一度に出す (命中の火花など、空いている枠の数まで、出した数を返す) 毎秒の放出 (`update`) は変えない
- `sprite_anim`: 2D のコマの列の再生 `SpriteRow` (フレーム番号と表示 ms、同じ番号の繰り返しで保持) と `SpriteAnimator` 整数 ms で進むので同じ入力は同じコマになる
- `SpriteAnimator::seek_by_distance`: コマを時間でなく進んだ距離で選ぶ 接地した足が地面の 1 点に留まる 返り値の位置に描く
- `tests/wasm2d.rs`: 生成した絵を実ブラウザの WebGL2 で描いて読み戻し 全画素を比べる 外部の画像に依存しない CI と preflight で `cargo test` と `min_passed.py` が実行し 件数を見る 準備は `scripts/wasm2d_browser_env.sh`
- feature `wasm` と `wasm2d`: ブラウザから使う入口 `Renderer2D` (WebGL2、nearest、呼んだ順に描く) と `SpriteAnimator`

### 修正

- 依存: alice-sdf / alice-physics を git の branch = main + version で引く (alice-det-math 0.6 の世代、rev の固定をやめる) alice-physics main の減衰は物体ごとの 1 秒あたりの率 (`linear_damping_rate` / `angular_damping_rate`) なので、`linear_damping` / `angular_damping` (1 秒あたりに失う割合 f) を率 `-ln(1 - f)` に変換して渡す (`Fix128::ln`、platform の `powf` を使わない) f = 1 は 1 step で止まる (従来どおり) 試験: N step の減衰が閉形式 `exp(-c·N·dt)` と一致、物体の率を外す変異と符号を反転する変異は red 書き出しの golden で動いたものは無い
- CI: `actions/cache` を v6 に (v5 は廃止予定の node20 で動き、actionlint が error にする)
- `wasm2d`: `Renderer2D::sprite` が拒む texture id の文を正した destroy の後は破棄済みと、texture が 1 つも無ければ未読み込みと、他は実在する id の範囲 (1 〜 読み込んだ数) を書く (以前は `ids 1..0` や空の範囲を出していた) 判定と文は全 target で compile する `texture_ids` にあり native の試験で確かめる

### 破壊的変更

- `bridge::TextProcessor::compress` は `Result<Vec<u8>, String>` を返す (以前は `Vec<u8>` で、圧縮できない時に実装が生の bytes などへ黙って置き換えるしかなく、`decompress` は自分が書いていない bytes を読んで別の error になった) 実装は失敗を `Err` で返し、呼ぶ側は `?` などで受ける
- `wasm2d` `Renderer2D::sprite`: `texture()` が返していない id を受けると何も描かずに `JsError` を返す (前は最後に bind した texture で黙って描いていた) id 0 (内部の白の texture、`rect()` が使う) も受けない JS からは例外になる 戻り値は `Result<(), JsError>`
- `vrm::VrmDocument::meta` は `vrm::Licence` (`Vrm1(VrmMeta)` / `Vrm0(vrm0::Vrm0Meta)`) になった 0.x の利用条件の項目は 1.0 の項目に移せないので、どちらも他方から作らず書かれたまま持つ 名前と最初の作者は `Licence::title` / `Licence::author` `VrmError::Vrm0` は無くなった (0.x は読む)
- `vrm_render::ToonParams` の `threshold` を MToon の `shading_shift` と `shading_toony` に替えた (以前の `threshold: x` は `shading_shift: -x, shading_toony: 1.0` と同じ描画)
- `humanoid::HumanoidBone` を VRM 1.0 の 55 骨 (指 30 本を含む) に、`ExpressionChannel` を VRM 1.0 の 18 preset (`Relaxed` / `Blink` / `LookUp` / `LookDown` / `LookLeft` / `LookRight` を追加) にした 網羅的な `match` は新しい variant の arm が要る 骨と表情は仕様の名前と相互に変換できる (`vrm_name` / `from_vrm_name`、`ExpressionChannel::presets`)、仕様に無い表情の名前は `Custom`
- `vrm_render::ToonPart` に `surface: Option<Surface>` が増えた struct literal は `surface: None` を足す (以前と同じ描画) `ToonTexture` は `key` を持つ
- `ExpressionSet::iter` は channel の順 (preset は enum の順、custom は名前の順) に並ぶ (以前は HashMap の順で決まっていなかった)
- `humanoid::Humanoid` の骨の対応表は骨の順 (enum の順) に並ぶ 同じ対応なら `Debug` の表示も反復の順も同じになる (以前は HashMap の順で、同じ対応でも instance ごとに違った)

### Added
- `vrm_render::ToonTerms` と `ToonRenderer::draw_parts_terms(parts, terms, clear)` / `draw_parts_terms_into(parts, terms, clear, view)`: 部品ごとの項 (`terms` は部品と同じ数、空なら既定) `cull_back` (裏面を描かない) / `rim` (`Rim`: 色、fresnel の冪、境界・ぼかし、antialias、影での弱め、基本色との混ぜ、裏面を除く、mask 画像) / `outline_times_base` (輪郭線の色に基本色を掛ける) / `base_level_only` (mip を使わず原寸で読む、色の帯のような data の画像) / `alpha_mask` (`AlphaMask`: 別の画像の赤で alpha を置換 / 乗算 / 加算 / 減算 = `AlphaMaskMode`、倍率と値、sRGB 復号の有無、cutout と blend は mask 後の alpha) / `linear_light` (色と texture を sRGB 復号して toon の混ぜと rim を線形光で行い最後に 1 回符号化) / `receive` (頂点ごとの受ける光 0..=1 を half-Lambert に掛けてから ramp、1 なら項なしと bit 一致) 値の範囲外と長さの不一致は `RenderError::BadTerms` (`check_terms`)
- `ToonRenderer::set_samples(1 | 4)` / `samples()`: 4 sample の MSAA で描いて view に resolve する (他の数は `RenderError::BadSamples`)
- `vrm_render::mip_chain(rgba, width, height)`: texture の mip 連鎖 (各段は前の段の 2x2 平均) texture は mip 付きで upload し、mip の間は最寄り、段の中は線形で読む
- `vrm_occlusion` (feature `physics`): `OcclusionScene::new(meshes, bias)` = 全部品の三角形を alice-physics の `TriMesh` (BVH) に、`attenuation(points, normals, toward_light)` = 各点から法線方向に bias ずらした点から光へ固定小数点の ray、当たれば 0 / 無ければ 1 (bit 一致) 空の scene や不正な入力は `OcclusionError`
- `vrm_render::ToonRenderer::gpu_created` と `GpuCreated` (作った buffer / texture / bind group の数)
- CI と preflight: `scripts/gated_tests.py` は feature で gate された試験 file が全て、その feature を有効にした min_passed の command で走り、件数 (file の `#[test]` の数) で数えられることを確かめる (比較 0 件は失敗) 他の repository と同じ bytes で共有し、違いは `scripts/gated_tests.toml` に置く (`mode` = `counted` (min_passed の件数まで) か `run` (走ることだけ)、`[[cover]]` = 全ての gated な file を走らせるべき command の file 群、`[unread]` = 読めない gate の file と理由、`ignored` = `run` (ignored の試験も走らせる) か `skip` (既知の欠陥の oracle として意図して ignore)) item の gate (`#[cfg]`) はその feature と file の gate (`#![cfg]`) を要し、counted では 1 つの command が全部を、run では gate ごとにどれかの command が満たす crate 自身への dev-dependency (`path = "."`) の feature は全ての command で有効、Cargo.toml の `[[test]] required-features` は file 全体の gate、YAML の折り畳み (`run: >-`) は 1 つの command、command 中の `$NAME` / `${NAME}` は同じ file の YAML `env:` か shell の代入だけの行 (1 行に複数、`export` / `local` / `readonly` / `declare -x` の後も、値は裸か引用符) の値に置き換える (未設定は何も有効にしない、`echo A=b` のような command の中の語は代入でない) feature は Cargo.toml の `[features]` で閉包を取り、既定の feature (`--no-default-features` で外れる)、`--all-features`、`-F`、`all(...)` は全ての feature を要する、`--lib` / `--doc` だけの command は試験 file を走らせない、`any(` / `not(` の gate は `[unread]` に無ければ失敗、`[unread]` の stale (無い file、読める gate) も失敗 設定が無い・mode が不明・cover が無い・glob が空・command が無い・比較 0 件は失敗 Python 3.11 以上 (`tomllib`) 読まないもの (`cargo hack` / `nextest`、`-p`、依存の feature、shell 変数で組む command) は script の冒頭に書いた 試験 58 件 (失敗を期待する試験は exit code でなく報告の文面で照合し、出力に traceback があれば失敗)、変異 46 件が全て red
- 試験: `tests/vrm_terms_teeth.rs` (rim の fresnel の冪・影での弱め・mask 画像・色と mask の alpha・線形光での裏面・antialias、輪郭線の基本色乗算を、それぞれが絵を変える値で閉形式に照合) と `tests/vrm_occlusion_reach.rs` (scene から遠い点の遮蔽) toon の項の変異 36 件のうち既存の試験で生き残った 9 件のうち 8 件がこれで red、残る 1 件 (符号化の経路で rim が裏面を飛ばす判定) は `rim_light` の同じ判定と重なる等価な変異 GPU の step と physics の step と preflight に件数で足した
- `vrm_render::ToonRenderer::with_device(device, queue, format, width, height)` は呼び手の device (browser の canvas・window) で作る (`new_headless` はこれを Rgba8Unorm で呼ぶ) `draw_parts_into(parts, clear, view)` はその format の view に描いて submit する (readback 無し) `draw_parts` は Rgba8Unorm の renderer だけが読み戻し、他は `RenderError::Readback` `resize(width, height)` で以後の画像の寸法を変える (1..=8192) `ToonTexture::key` は呼び手がその bytes に付ける名前で、同じ key の texture は 1 度だけ upload して以後の draw で使い回す (`forget_textures` で捨てる、`None` は毎回 upload) 試験 `tests/vrm_render_target.rs` (4 件: view に描いた bytes が readback と一致、Bgra8Unorm では赤と青が入れ替わり readback は拒否、resize 後の寸法と画素、範囲外の寸法の拒否、key の upload が 1 度で forget まで残ること) 変異 5 件が red
- texture 付きの toon (`vrm_render::Surface` と `ToonPart::surface`): 頂点ごとの UV、基本色に掛ける texture と陰の色に掛ける texture (`ToonTexture`、RGBA8 で上の行から、bytes はそのまま)、UV 変換 (`UvTransform`、`KHR_texture_transform` の `offset + rotation(scale * uv)`)、alpha の描き方 (`AlphaMode::Opaque` / `Mask(cutoff)` / `Blend`) sampler は linear で repeat mask は cutoff 未満の fragment を描かず (輪郭線も)、blend は不透明な部品の後に部品の順で深度を書かずに重ねる `check_surface` は UV の数と有限性、texture の寸法 (1..=8192) と bytes の長さ、変換の有限性、cutoff (0..=1) を検査し、draw は部品の番号つきで `RenderError::BadSurface` を返す device の上限を超える texture も同じく拒否する headless の device は adapter の 2D texture の上限を要求する (以前は downlevel の 2048 で、4096 の texture を作ると panic した) 試験 `tests/vrm_surface.rs` (13 件: 2 x 2 の texture の texel の中心を全頂点で読み、texel ごとの色・色の掛け算・offset / scale / 回転と repeat・陰の texture・mask の cutoff と奥の部品の透け・blend の混色と順序と深度・linear の filter (拡大と縮小)・両方向の repeat・4096 の texture・拒否を手で計算した値と比べる) mask の部品では輪郭線も cutoff 未満で描かない試験を `tests/vrm_outline.rs` に 1 件 変異 12 件が red CI の gpu-oracle に vrm_surface=13 と vrm_render_target=4、vrm_outline は 8
- VRM 0.x (`extensions.VRM`) を同じ `VrmModel` に読む (`vrm::read_vrm` / `read_vrm_json`、`vrm0`): 人型の骨は 1.0 の名前に (親指は `thumbProximal` → `thumbMetacarpal`、`thumbIntermediate` → `thumbProximal`)、表情の preset は 1.0 の名前に (`a` → `aa`、`joy` → `happy`、`blink_l` → `blinkLeft` 等、大小文字は問わない)、`unknown` は group の名前の custom、bind の mesh はそれを持つ最初の node に、重みは 0..100 から 0..1 に 視線は `firstPerson` (`xRange` = 入力の最大、`yRange` = 出力の倍率) 材質は `materialProperties[i]` の `VRM/MToon` を 1.0 の MToon に、参照実装の移行と同じ式で換算 (色は sRGB から linear、`_ShadeShift` / `_ShadeToony` の陰の範囲から 1.0 の shift と toony、輪郭線の幅は world が cm から m、screen が画面の高さの半分に対する % から高さに対する比、lighting mix は混色の mode の時だけ) 0.x の model は −Z を向くので、読む時に Y 軸まわりに 180° 回して +Z を向ける (位置・法線・morph の差分・node の移動と回転・inverse bind matrix) 視線の offset は書き出した側の左手系で既に +Z を向いているので x の符号だけ変える 試験 `tests/vrm0_reader.rs` (8 件: 手で置いた fixture を 0.x に書き換え、1.0 として読んだものを手で回した値と、skin した頂点が回した値になることを比べる、換算の値は手で計算、不正な部品の拒否と壊れた bytes で panic しないこと) 変異 40 件が red 例 `vrm_pose_demo` は 0.x の利用条件も表示する
- 輪郭線 (MToon 1.0 の inverted hull): `vrm_render::Outline` (`OutlineMode::World` = model の単位の幅、`OutlineMode::Screen` = 画像の高さに対する幅、色、lighting mix) と `ToonPart::outline` 面を法線に沿って幅だけ押し出し、表の面を culling して描き、色は `outline_color * mix(1, 面の光の色, lighting_mix)` screen の幅は clip の w を掛けて深さに依らず、横は aspect で割って縦と同じ画素数 `Outline::from_material` は VRM の材質から作る (mode が none か幅 0 なら無し) 読み手は `vrm::MToon` に `outline_width_mode` (`OutlineWidthMode`、既定 none)、`outline_width` (既定 0、負は拒否)、`outline_color` (既定 0)、`outline_lighting_mix` (既定 1、0..=1 の外は拒否) を読む draw で部品の番号つきに検査し、拒否は `RenderError::BadOutline`
- 顔の描き込み `vrm_render::FacePaint` (`PaintShape::Ellipse` / `PaintShape::Stroke`、最大 `MAX_PAINT_SHAPES` = 32) と `ToonPart::paint`: toon shader が fragment ごとに face plane (`to_face` の行列で world から移した xy、z が `min_depth` 以上の所だけ) で形の符号付き距離を評価し、内側を後の形ほど上に、光に依らない平らな色で塗る 楕円は (|(p - c) / r| - 1) min(r)、stroke は 2 次曲線を 9 点で折れ線にした距離から半幅を引く 目・眉・睫毛・口を mesh でなく面の上の法則として持ち、表情は形の数値の変化になる `check_paint` (形の数、有限、半径と半幅が正) を draw の前に部品の番号つきで当て、拒否は `RenderError::BadPaint` 試験 `tests/vrm_face_paint.rs` (CPU 1 件 + GPU 4 件、画素は手で計算) を `gpu-oracle` と preflight に追加 (vrm_face_paint 5 件)
- `vrm_render::ToonPart` と `ToonRenderer::draw_parts`: 複数の primitive を、それぞれの材質・光・視点で 1 枚の画像に 1 つの depth buffer で描く (近い fragment が遠い fragment を部品の順に依らず隠す) 部品が無い時と、`check_mesh` が拒否する部品 (番号を添える) は `RenderError::BadMesh` `draw` は 1 部品の `draw_parts` 試験 `tests/vrm_render_parts.rs` (GPU 3 件、画素は view-projection から手で計算: 近い部品の青が両方の順で残る / 遠い部品だけの所は赤 / 外は clear、1 部品は `draw` と同じ bytes、空と不正な部品の拒否) を `gpu-oracle` と preflight の GPU step に追加 (vrm_render_parts 3 件) 例 `vrm_toon_offscreen` は最初の mesh の primitive を全て (材質ごとに) 描く

- VRM の材質: 読み手は `VrmModel::materials` (`Material`: 名前、`pbrMetallicRoughness.baseColorFactor` (既定 1)、`VRMC_materials_mtoon` の `MToon` (`shadeColorFactor` 既定 0、`shadingShiftFactor` 既定 0、`shadingToonyFactor` 既定 0.9、0..=1 の外は拒否))、`MeshPrimitive::material` (存在しない材質の index は拒否) を読む toon 描画は MToon 1.0 の陰影 (`s = dot(n, l) + shift`、`t = clamp((s + 1 - toony) / (2 - 2 toony), 0, 1)`、toony 1 で 0 の段差、色 = `mix(shade, base, t)`) にし、`ToonParams::from_material` で材質から parameter を作る 試験 `tests/vrm_mtoon.rs` (CPU 4 件 + GPU 1 件、値は fixture の材質から手で計算、GPU の試験は CI の `gpu-oracle` で lavapipe に走らせ件数を確かめる) fixture に MToon の材質を足した
- `scripts/min_passed.py --no-ignored`: 名前を挙げた binary に ignored の試験が 1 件でもあれば失敗する `gpu-oracle` と preflight の GPU step で使い、`#[ignore]` の GPU 試験が `--include-ignored` で実際に走ったことを件数と合わせて確かめる (vrm_mtoon は 5 件) 試験 `scripts/test_min_passed.py` (9 件) を同じ step で先に走らせる
- VRM の視線: 読み手は `VRMC_vrm.lookAt` を `VrmDocument::look_at` (`LookAt`: 型 `LookAtKind::Bone` / `Expression`、`offsetFromHeadBone`、4 つの `RangeMap` (仕様の既定は入力の上限 90 度・出力 10)) に読む `VrmPose::set_look(yaw_left_deg, pitch_up_deg)`: 表情の型は lookLeft / lookRight を水平の outer の map、lookUp / lookDown を垂直の map で重みに (0..=1)、骨の型は目の骨を +Y (yaw、外向きは outer・内向きは inner の map) と -X (pitch) に map した度数だけ休止の回転の後に回す 重みが 0 でない視線の表情が model に無ければ `PoseError::UnknownExpression`、lookAt が無ければ `PoseError::NoLookAt` range map は仕様に既定値が無く、省略時は参照実装と同じく両方の型で 90 → 10 (表情の重みは 0..=1 に clamp するので 9 度で飽和)、入力の上限が 0 の時は入力が 0 なら 0、それ以外は出力の scale (仕様の推奨) 試験 `tests/vrm_look_at.rs` (8 件、fixture の対応表から手で計算) fixture に lookAt と lookLeft / lookUp を足した
- `VrmPose::posed_normals`: morph target の法線の差分を掛け、混ぜた skinning 行列 (skin が無ければ node の world 行列) の 3x3 の逆転置で回し、長さを 1 に戻した法線 法線の無い primitive は `PoseError::NoNormals` `MeshPrimitive::target_normals` (morph target の NORMAL、無い target は `None`) 例 `vrm_toon_offscreen` は pose した法線で描く fixture の target 0 に法線の差分を足した
- `call_fx` module: RGBA8 の画像に通話の劣化 (block 化・色ずれ・色の bit 数・走査線・noise) を整数の算術だけで掛ける `apply` / `CallFx` (同じ画像と parameter なら全 target で同じ bytes)、映像のコマ止めの `FrameHold` 試験 `tests/call_fx.rs` (5 件、手で計算した小さな場合と、独立実装 `scripts/call_fx_reference.py` (標準 library の Python) が書いた 9 件の結果の SHA-256) CI の test job と preflight で `scripts/call_fx_reference.py --check` を走らせる 例 `vrm_toon_offscreen` に劣化の段 (0〜3) の引数を足した 開発用の依存に `sha2` を足した
- `vrm_render` module: pose した VRM の primitive を 2 階調の toon shader で画面外の画像に描く `ToonRenderer` (`gpu` feature、RGBA8 を上の行から返す) と、shader の WGSL `toon_wgsl` (naga で検査)、upload の前に mesh を検査する `check_mesh` skinning と morph は CPU の `VrmPose` の結果を使う 試験 `tests/vrm_render.rs` (shader の検査と mesh の拒否は常に、GPU の 2 件は手で計算した被覆と明暗を画素で確かめる) CI に software の adapter (Mesa の lavapipe) で `#[ignore]` の GPU 試験を走らせる job `gpu-oracle` を追加 (hd2d_postfx の GPU 試験も含む、走った件数を `scripts/min_passed.py` で確かめ、adapter が無ければ失敗)、preflight にも同じ step を追加 例 `examples/vrm_toon_offscreen.rs` (PPM を書き出す)
- `Humanoid::bind_from_vrm_document`: VRM の文書の骨を全部結び、仕様に無い骨の名前を返す (`bind_from_vrm` は黙って落としていた) `VrmPose::apply_expression_set`: `ExpressionSet` の channel を同じ VRM 名の表情に掛け、model に無い表情の名前を返す 試験 `tests/vrm_humanoid.rs` (5 件、仕様から写した骨 55 と preset 18 の名前の表で照合)
- `vrm_pose` module: VRM の model を CPU で pose する `VrmPose` (表情の重み → morph target の重み (bind の重みとの積の和を 0..=1 に clamp)、morph target、node の TRS と親子、skinning の順は glTF 2.0 のとおり morph → skin) skinning は既存の `skeleton::apply_skin_cpu` を使う node の循環・2 つの親は `PoseError::NodeCycle`、範囲外・非有限の入力は error 試験 `tests/vrm_pose.rs` (6 件、値は fixture の数から手で計算) 例 `examples/vrm_pose_demo.rs` (license の欄・表情ごと・骨を動かした時の pose を表示)
- `vrm` module: VRM 1.0 の読み手 `read_vrm` (GLB の JSON / BIN chunk、`VRMC_vrm` の meta を license の全項目で (`VrmMeta`、仕様の既定値と値の集合で検査、範囲外は `VrmError::BadValue`、`licenseUrl` 無しは `Missing`)、humanoid の骨、全ての表情の morph target の bind (preset と custom)、mesh の POSITION / NORMAL / TEXCOORD_0 / JOINTS_0 / WEIGHTS_0 (正規化整数を含む) / indices / morph target の差分、skin と逆 bind 行列、node) `split_glb` / `read_vrm_json` も公開 長さと offset は使う前に bytes と照らし、file が言う数で確保しない 壊れた file は `VrmError`、VRM 0.x は `VrmError::Vrm0` 試験 `tests/vrm_reader.rs` (9 件) は `scripts/vrm_fixture.py` (標準 library の Python、仕様から bytes を手で並べる) が書いた `tests/data/vrm/tiny.vrm` と期待値 `expected.txt` で照合し、全ての前置部分と全 byte の反転で panic しないこと、範囲外の参照の拒否を確かめる CI の test job と preflight で `scripts/vrm_fixture.py --check` を走らせる

### Changed — dependencies

- 依存: `alice-sdf` の git rev を `19efcf7` から `5c8a364` (7.0.0、Catmull–Clark の `mesh::subdiv` を含む) に変更
- 依存: `alice-sdf` を registry の 1.9.2 から git 依存 (rev `19efcf7`、7.0.0、alice-det-math 0.5.2 git `2d01c63`) に変更
- 依存: `alice-physics` の git 依存を rev `b672ff2e` (4.0.0、alice-det-math 0.5.2 git `2d01c63`) に変更 どの feature の組でも alice-det-math は 1 版
- CI: `physics` feature の clippy と test を ubuntu で実行する job を追加 (test は binary ごとの最小件数 lib 1044 / physics_hub_analytic 23 / physics_hub_degenerate 10 を `scripts/min_passed.py` で検査)、preflight にも同じ step を追加
- CI: 公開する文面の検査 (`Public text` workflow、`scripts/public_text.sh`) を追加 ALICE-Law の `scripts/public_text_check.py` を `.github/public-text-pin` の revision で取得し、SHA-256 が一致した時だけ使って、HEAD の全 tracked file (path と本文) と送った commit (message・追加行・追加 path) を読む 何も比較できなければ失敗する preflight でも走る

### Fixed
- `vrm_render::ToonRenderer` は GPU の object を画像ごとに作らない 以前は描くたびに部品ごとの vertex / index / parameter buffer と bind group、key の無い texture (1 x 1 の白を含む)、depth と multisample の target、readback の target と buffer を作っていた wgpu の web backend は drop で GPU の memory を解放せず JS の garbage collector に任せるので、browser で描き続けると 1 秒に約 1 GiB の object が溜まった 今は部品の位置ごとに保持して `write_buffer` で書き換え、入らない時だけ作り直し (古い方は `destroy`)、bind group は入力 (parameter buffer と 4 つの texture、sampler) が変わった時だけ、target は大きさか sample 数が変わった時だけ作る key の無い texture は bytes が前と同じなら upload しない 画像は作り直す renderer と byte 単位で同じ

- VRM / glTF の node の `matrix` (列優先 4x4) を読む 以前は translation / rotation / scale だけを読み、`matrix` で書かれた node は黙って単位行列になっていた `matrix` を T · R · S に分解し (列の長さが scale、正規化した列が回転、行列式が負なら x の scale を負に、四元数は w を負にしない側)、仕様が許さないものは `BadValue` (`nodes[i].matrix`) で断る: TRS と同時に書かれたもの、有限でない値、最後の行が 0 0 0 1 でないもの、長さ 0 の列、直交しない列 (shear) 0.x の file では他の node と同じく 180° 回す 試験 `tests/vrm_node_matrix.rs` (6 件: 手で組んだ行列が元の TRS に戻り、pose した world 行列が与えた行列に一致する、四元数の 4 つの分岐を w が 0 でない回転と全成分が 0 でない回転で全て通る、鏡像、0.x、断る行列) 四元数は長さ 1 に直す 長さ 0 の列 (scale 0) は glTF では許されるが、その軸の回転が決まらないので推測せず断る 変異 26 件が red

- `call_fx` の doc に noise の分布 (65536 値を 2a + 1 に畳む剰余の偏りを除いて一様、`a` は `u8` なので 2a + 1 は最大 511) を書いた
- `vrm_pose::VrmPose::new` は範囲外の子の index を panic でなく `PoseError::NoSuchNode` で拒否する (公開の `VrmModel` を手で組んだ場合) `set_rotation` は長さの 2 乗が 1 から 1e-4 を超えて離れた quaternion を `PoseError::NotUnitRotation` で拒否する (glTF の回転は単位 quaternion)
- `window` feature を単独で有効にすると build できなかった (`ui_renderer` が `window` だけで gate され、`ui` feature の `crate::ui` を使っていた) `ui_renderer` を `window` と `ui` の両方で gate する
- CI: Cargo.toml の各 feature を単独で `cargo check --lib --no-default-features --features <f>` する job と `scripts/each_feature.py` を追加 (feature の一覧は Cargo.toml から読む、check の失敗と 0 件は失敗、`default` / `full` は理由付きで除外 (`python` / `godot` は `ffi` だけを有効にする feature なので check に含める)、Linux では `audio_output` のために ALSA の header を入れる)、preflight にも同じ step を追加
- `parse_vrm_json` / `parse_vrm_full` を `vrm::read_vrm_json` の上で読む (JSON を 2 か所で読まない) 表情の重みは従来どおり最初の bind の値 meta の必須項目が欠けた・値が仕様の外の chunk は `None` になる
- 依存: `alice-physics` の git 依存 (rev `51b34e4`) に `version = "1.5"` を書いた (その rev の版は 1.5.0) version の無い git 依存は publish する crate で版に置き換えられず、固定した commit の版とも比べられない 解決される commit は変わらない

### Changed — breaking: rigid-body physics delegated to ALICE-Physics (`physics` feature)

- **Breaking:** `physics3d` / `collision` / `joint` moved behind the new
  `physics` feature (off by default, not part of `full`). It pulls in
  `alice-physics` (`AGPL-3.0-or-later OR LicenseRef-Commercial`), so a
  distributed build with this feature is subject to those terms
- **Breaking:** `physics3d` is handle based: `PhysicsWorld::add_body(BodyDesc)`
  returns a `BodyHandle` (index + generation), and bodies are read and changed
  through `position` / `set_velocity` / `apply_impulse` / ... The old
  `RigidBody` type with pub fields, `PhysicsWorld::bodies` / `contacts` /
  `gravity` fields, `step(dt)`, `broadphase*` and `resolve_contact` are removed
- **Breaking:** `joint::solve_joints` (direct position writes) is removed;
  joints are added with `PhysicsWorld::add_joint` / `remove_joint` and solved
  by the inner world. `Joint::body_a` / `body_b` are `BodyHandle`s,
  `RagdollDef` holds handles
- **Breaking:** `collision::gjk` lost its `max_iterations` argument and
  `GjkResult::Indeterminate` (two values: `Intersecting` / `Separated`)
- **Breaking:** `easy::Game::add_physics_body` needs the `physics` feature and
  returns a `BodyHandle`
- **Behavior change:** integration is ALICE-Physics XPBD in 128-bit fixed point
  with substeps; `PhysicsWorld::update(frame_dt)` runs whole fixed steps
  (results do not depend on the frame rate)
- **Behavior change:** `linear_damping` / `angular_damping` mean the fraction
  of velocity lost per second
- **Behavior change:** `PhysicsConfig::default()` is gravity `(0, -9.81, 0)`,
  `fixed_dt` 1/60, `substeps` 4, `max_steps_per_update` 8, `broadphase`
  `DynamicTree` (1000 spheres: about 12 ms per step on an arm64 10-core
  machine)
- **Behavior change:** a body collides only with a positive `radius`; joints
  are read in world space at creation and turn with the bodies; hinge and
  cone-twist pivot at body A (the cone-twist twist limit is now enforced)
- **Behavior change:** `collision::mesh_vs_sdf` returns a unit normal (it
  used to pass `sdf_normal` through unnormalised)

### Fixed

- Two overlapping bodies passed through each other and swapped places (the
  contact normal and the resolution used opposite directions)
- `apply_impulse` and contact impulses had no effect on the next step (the
  integrator did not read the velocity)
- `easy::Game::add_physics_body` added to a temporary world and always
  returned 0; bodies now live in `EngineContext::physics`
- MCP `physics_add_body` was listed but not implemented, and `physics_step`
  only advanced the clock; both now act on `EngineContext::physics`
- `joint::build_ragdoll` joined consecutive bones with zero anchors (bones
  collapsed onto one point); the pivot is now the parent bone

### Added

- `physics3d::BodyHandle` / `JointHandle` (`to_bits` / `from_bits` for text
  protocols), `BodyDesc`, `BodyKind`, `PhysicsConfig`, `Broadphase`
- `PhysicsWorld::contacts()` (normal from `body_a` to `body_b`),
  `set_kinematic_target`, `apply_force` / `apply_torque` (act over the next
  fixed step), `is_sleeping` / `wake`, `total_kinetic_energy`, `inner()`
- `collision::contact` (EPA penetration, `ConvexContact`)
- `impl CollisionProvider for PhysicsWorld` (sphere cast / AABB overlap with
  each body's own radius)
- `EngineContext::physics`, set from `EngineConfig` (gravity, fixed step, step
  cap) and advanced by `Engine::frame`
- `physics3d::sdf_ccd` delegates to `alice_physics::sdf_ccd::sphere_trace_sdf_field`
  through `DistanceSdfQuery` (the normal comes from ALICE-Physics' central
  differences); `collision::mesh_vs_sdf` to
  `alice_physics::sdf_collider::collide_point_sdf_field`. A sphere that starts
  inside the surface hits at `time_of_impact = 0`
- Examples `fps` / `racing` / `sandbox` registered (`physics` feature);
  `physics_sandbox` and `constraint_demo` now require `physics`

### Changed — breaking: MCP handshake の実装に伴う `mcp` module の型変更

- **`initialize` を実装** — これが無いため MCP client は接続を完了できず、実装済の
  8 tool は実際には到達不能だった `protocolVersion` は client の要求を echo し、
  省略時は新 const `MCP_PROTOCOL_VERSION` (`2024-11-05`) を返す `capabilities.tools`
  と `serverInfo` (`alice-game-engine` / `CARGO_PKG_VERSION`) を宣言する
- **`ping` を実装** (spec の標準 method、空 result)
- **notification に応答しなくなった** — JSON-RPC 2.0 は id の無い要求への応答を禁じて
  おり、`notifications/initialized` に応答すると client が session を切る これに伴い
  **`McpRequest.id` が `u64` → `Option<u64>`**、**`McpHandler::handle` が
  `McpResponse` → `Option<McpResponse>`** (breaking、ただし consumer は本 crate 内の
  `easy::Game::mcp_call` / `examples/mcp_controlled` / `bin/mcp_server` のみ)
- stdio loop は `None` を受けたら何も書かずに次の行へ進む
- 検証: stdio に `initialize` → `notifications/initialized` → `ping` → `tools/list` を
  流して**応答 3 行** (= notification に応答していない) / `tools` 8 個 / echo された
  `protocolVersion` を確認 test 5 本追加 (handshake / notification / ping)

### Changed — SDF law delegated to `alice-sdf` (single source)

- `sdf::SdfPrimitive::eval` and `sdf::apply_op` no longer carry their own
  distance / smooth-blend formulas: they call `alice_sdf::primitives::sdf_*`
  and `alice_sdf::operations::sdf_smooth_*` (new dependency
  `alice-sdf = "1.9.2"`, `default-features = false`). Engine parameter
  conventions are unchanged (`height` = full height, `Cone` base at `y = 0`);
  cone distances are now exact instead of the previous approximation (same
  zero set).
- `impl From<&SdfPrimitive> / From<&SdfNode> for alice_sdf::SdfNode` —
  lossless conversion into the ALICE-SDF tree.
- `sdf::marching_cubes` / `marching_cubes_parallel` / `dual_contouring` now
  delegate to `alice_sdf::mesh::{marching_cubes, dual_contouring}`; the
  engine's own edge / triangle tables and DC solver (~700 lines) are removed.
  `marching_cubes_parallel` is an alias of `marching_cubes` (ALICE-SDF's
  implementation is Z-slab parallel already). `adaptive_marching_cubes`
  keeps its octree driver but meshes leaves through the delegated function.
- `sdf2d::Sdf2dPrimitive::eval` / `Sdf2dOp::SmoothUnion` delegate to
  `alice_sdf::primitives::{sdf_circle_2d, sdf_rect_2d, sdf_rounded_rect_2d,
  sdf_segment_2d, sdf_polygon_2d_xy}` and `operations::smooth_min` (extruded
  shapes evaluated on `z = 0` with an unbounded half height, where the
  extrusion is the identity; the triangle is the exact 3-vertex polygon
  distance). Engine conventions kept (`Segment::thickness` = full width).
  `sdf2d::alice_sdf_parity` pins the 2D law to the extruded ALICE-SDF nodes.
- Tests: `sdf::alice_sdf_parity` (every primitive / op / transform vs
  `alice_sdf::eval` on 500 points) and `simd_eval::alice_sdf_lane_parity`
  (`sdf_sphere_x8` / `sdf_box_x8` lanes vs `alice_sdf::primitives`; the SIMD
  helpers remain local copies because ALICE-SDF has no scalar-function SIMD
  API).

### New modules

- **`environment_trajectory`** — Language world model / agent simulator
  trait. `EnvironmentTrajectory: Send + Sync` with
  `predict_next(history, action) → Observation` + `schema()` +
  `is_ready()`. Opaque `Action::Custom { kind, payload }` and
  `Observation::Custom { kind, payload }` enums for forward
  compatibility, `Turn { action, observation }` for trajectory storage,
  `EnvironmentSchema { task_description_hash, action_space_kinds,
  stateful }` for the static descriptor. `MockEnvironmentTrajectory`
  with `echo` / `fixed` / `xor` behaviours co-located in the module.
  Eight unit tests + one doctest, including a `Box<dyn Trait>` contract
  test. Enables ALICE-LLM / ALICE-Cognitive / ALICE-Metaverse and
  third-party language world models to plug in as NPC simulators or
  Sim RL environments without owning the inference backend.
- **`decal`** — Deferred decal projection (Wicked-inspired). `DecalData`
  (albedo / normal / color / opacity / layer_mask / blend_mode),
  `DecalBlendMode` (AlphaBlend / Multiply / Additive with stable shader
  IDs), `DecalDraw` with pre-computed inverse world matrix and OBB→AABB
  helper for frustum culling.

### Existing modules — additions

- **`joint`** — Three new `JointKind` variants (Wicked-inspired
  `ConstraintComponent`):
  - `Slider` (prismatic, 1-axis slide with min/max offset clamp)
  - `Fixed` (weld, holds `B - A == offset`)
  - `ConeTwist` (humanoid hip / shoulder, swing half-angle clamp;
    `twist_half_angle` stored but not enforced by the position-based
    solver)
  Constructors: `Joint::slider` / `Joint::fixed` / `Joint::cone_twist`.
  Example: `cargo run --example constraint_demo` (piston + weld + cone
  twist scenes).

### v0.7 wave 12 — P2P bridge stack

Six new dedicated P2P bridge traits so the engine can plug into
real peer-to-peer stacks (libp2p, WebRTC, custom DHT) without
owning the wire protocol. Each ships with a `Mock*` test
implementation that exercises the contract.

- **`PeerIdentity`** — `peer_id` / `sign(message)` /
  `verify(peer_id, message, signature)` for Ed25519-style
  authenticated peers.
- **`PeerDiscovery`** — `announce(self_addr)` / `known_peers()`
  (returns `PeerAddress { peer_id, multiaddr }`) / `forget(peer_id)`
  for mDNS / DHT bootstrap / manual peer tables.
- **`NatTraversal`** — `gather_candidates() → Vec<IceCandidate>`
  (host / srflx / relay) / `pair_with(remote, candidates)` /
  `punch_hole(remote)` for STUN / TURN / ICE.
- **`DhtProvider`** — `put(key, value)` / `get(key) → Option<Vec<u8>>` /
  `find_peers(key)` for Kademlia-style key-value lookup.
- **`GossipProvider`** — `subscribe(topic)` / `unsubscribe(topic)` /
  `publish(topic, payload)` / `drain_inbox() → Vec<GossipMessage>` /
  `peer_count()` for libp2p `gossipsub`-style fanout.
- **`CrdtSync`** — `local_update(key, value)` / `encode_delta()` /
  `apply_delta(bytes)` / `snapshot()` for CRDT (Automerge / Yjs /
  RGA) state convergence between peers.

Bridge surface is now **27 traits** (= 15 from Wave 0 + 6 from
Wave 11 + 6 from Wave 12).

### v0.7 wave 11 — ALICE-xxx eco-system bridges

Six new `bridge::*` traits so the engine can plug into the rest of
the ALICE Eco-System without picking up the implementing crate as
a hard dependency. Each trait ships with a `MockX` test
implementation that proves the contract is round-trip-safe.

- **`SyncProvider`** (= ALICE-Sync) — `publish(topic, payload)` +
  `poll()` + `subscribed_topics()` for multiplayer / scene-sync
  pub/sub.
- **`CognitiveProvider`** (= ALICE-Cognitive) — `perceive` /
  `decide → CognitiveAction` (Idle / Move / Speak / UseAbility /
  Custom) / `learn(reward)` for NPC AI brains.
- **`MediaCodec`** (= ALICE-Codec) — `encode_frame` / `decode_frame`
  + `format_name` for replay capture and cinematic playback.
- **`LolScriptProvider`** (= ALICE-LOL) — `compile_lol(source) →
  SDF JSON` so DSL authoring drops straight into the engine.
- **`VfxProvider`** (= ALICE-Visual) — `spawn_effect(name, x, y, z)`
  + `active_effect_count()` for higher-level VFX without a hard
  dep on a specific VFX implementation.
- **`AssetCacheProvider`** (= ALICE-Cache) — `get` / `put` /
  `remove` / `len` for streamed / network-loaded resource caching.

Bridge surface is now 21 traits (= 15 from Wave 0 + 6 new),
covering every ALICE-* crate that has a sensible game-engine
integration point.

### v0.7 wave 10 — GUI stack v2 (grid + animation + text input + notify)

Builds on the Wave 9 foundation so the engine's GUI surface
reaches Web / React parity.

- **`grid`** — CSS-Grid style layout solver alongside `flex`.
  `TrackSize::Fixed(px)` / `Fraction(weight)` (CSS `fr` analogue)
  / `Auto` + per-cell `column_span` / `row_span`. Useful for
  dashboards, photo galleries, header bars with named columns.
- **`ui_animation`** — `UiTransition` + 5 `Easing` curves (Linear /
  EaseIn / EaseOut / EaseInOut / Spring). `set_target(value, dur)`
  starts the animation, `tick(dt)` advances it. Mid-flight target
  changes restart the curve from the current value (responsive UI
  feel). Useful for hover / pressed / focused state interpolation.
- **`imgui::text_input`** — single-line text field. `UiInput` gains
  `typed: Vec<char>` + `backspace: bool` so any host input layer
  can forward keystrokes. Records `UiInteraction::TextInputEdited`
  / `TextInputFocused` for game-side handlers.
- **`notify`** — `NotifyCenter` toast / modal queue. `push` adds
  a `Notification` (Info / Success / Warning / Error severities);
  `tick(dt)` auto-dismisses toasts and leaves modals; `active()`
  returns modals first then toasts in arrival order. Capacity caps
  drop the oldest toast but never a modal.

### v0.7 wave 9 — Bevy-style GUI stack

Four new modules + theme bring the engine's UI surface up to
parity with the bevy_ui / bevy_egui / bevy_inspector_egui trio.

- **`flex`** — Flexbox layout solver. `FlexDirection` (Row /
  Column) × `JustifyContent` (Start / Centre / End / SpaceBetween /
  SpaceAround) × `AlignItems` (Start / Centre / End / Stretch) with
  `flex_grow` weight + uniform `gap`. `solve(container, layout,
  children) → Vec<ResolvedChild>` returns per-child rects.

- **`imgui`** — Immediate-mode GUI builder
  (egui / `bevy_egui` style). `UiContext::new(UiInput)` creates a
  per-frame builder, widgets `label` / `button` / `slider` /
  `checkbox` record [`UiCommand`]s for the renderer + interaction
  events for game logic. Auto vertical stacking, hit-testing
  against the cursor + primary press / release flags.

- **`inspector`** — Scene-graph inspector (`bevy_inspector_egui`
  style). `Inspector::rows(&scene)` returns a flat `Vec<InspectorRow>`
  with depth-indented names + per-kind label; `Inspector::detail(
  scene, id)` returns the `(field, value)` pairs for the right-side
  property panel. Read-only by design — mutations route through
  `Editor::apply` so undo/redo stays consistent.

- **`theme`** — `UiTheme` colour palette + spacing scale + font
  size scale, with `dark` / `light` presets (= IDE default / Material
  Design). Stateless, serde round-trippable.

### v0.7 wave 8 — ALICE-SDF feature port

Adopts six high-value features from `ALICE-SDF` so the engine's
in-tree SDF support catches up to the standalone crate without
adding it as a dependency.

- **Adaptive Marching Cubes** (`sdf::adaptive_marching_cubes`) —
  octree refinement on top of the existing MC: skips empty octants,
  subdivides only where corner-vs-centre error exceeds a threshold,
  falls back to the standard `marching_cubes` at the leaves.
- **Dual Contouring** (`sdf::dual_contouring`) — one vertex per cell
  placed at the average surface intersection plus stitched quads
  across sign-changing edges. Sharp edges survive better than MC;
  QEF refinement omitted for now (= still close to ALICE-SDF
  output for organic shapes).
- **`sdf::shell_offset`** — `(eval(p) + offset).abs() - thickness/2`
  turns any SDF into a hollow shell, with optional offset shift.
- **Volume / Surface Area Monte Carlo** (`sdf::volume_monte_carlo`,
  `sdf::surface_area_monte_carlo`) — deterministic PRNG samples a
  bounding box and returns `(estimate, standard_error)`. Validated
  against the unit sphere's known volume and area.
- **`sdf2d` module** — 5 primitives (`Circle`, `Box`, `RoundedBox`,
  `Segment`, `Triangle`) + 4 boolean ops (Union / Intersect /
  Subtract / SmoothUnion) + `sample_grid` for icon / font /
  UI-mask rasterisation.
- **`heatmap` module** — `heatmap_slice(node, axis, depth, ...)`
  samples an SDF slice and returns an RGBA buffer ready to upload
  to `Rgba8Unorm`. Four scientific colormaps (CoolWarm, Binary,
  Viridis, Magma).

### v0.7 wave 7 — end-to-end demos + Android app

- **virtual_shadow caster demo** —
  `templates/virtual_shadow_demo.rs` allocates one atlas page,
  runs a depth-only render pass through
  `VirtualShadowGpu::render_caster_to_page` writing a fixed depth
  (`0.42`), then reads back the centre + a foreign-page texel to
  prove the viewport restriction. Verified on Apple M3
  (= inside `0.420`, outside `1.000`).

- **Android Studio sample app** — new `android/` directory ships
  a complete minimum-viable Android Studio project:
  `settings.gradle.kts` / `build.gradle.kts` / `app/build.gradle.kts`
  + `AndroidManifest.xml` + `AliceGameEngine.java` (JNI wrapper,
  `AutoCloseable`, opaque `long` handle, phase constants) +
  `MainActivity.java` (Choreographer-driven tick + touch
  forwarding). Native build path documented in `android/README.md`
  (= `cargo-ndk` 一発で `libalice_game_engine.so` ⇒
  `jniLibs/arm64-v8a/`).

- **Cubemap sky GPU demo** —
  `templates/cubemap_sky_demo.rs` runs
  `render_sky_to_faces` on a real GPU, reads back all 6 faces of
  the `Rgba16Float` cube texture, decodes the centre half-float
  texel per face, and asserts the procedural sky filled the texture
  with the expected gradient. Verified on Apple M3 (= +Y zenith
  blue / -Y horizon warm / sides smooth gradient).

- **`virtual_shadow` atlas texture usage** — `COPY_SRC` added so
  shadow data can be read back to host memory (= unit tests, screen
  capture, debug overlays).

### v0.7 wave 6 — driver demos + JNI bridge

Closes the four residual items from Wave 5.

- **TLAS bottom-up dispatch demo** —
  `templates/gpu_bvh_refit_demo.rs` builds a small BVH, dispatches
  `gpu_bvh_interior_refit_compute` once per
  `Bvh::levels_bottom_up()` slot, reads back the root node, and
  asserts the GPU-refit AABB matches the CPU-built scene bounds.
  Verified on Apple M3 (= 3 levels, root bounds = scene bounds).

- **`virtual_shadow::render_caster_to_page`** — one-page depth
  render driver: opens a depth-only render pass scoped to the
  page's atlas viewport (= `set_viewport` with `page_uv_offset`),
  invokes the caller's `draw_callback`, and submits. The smallest
  driver an engine needs to fill exactly the dirty pages of a
  virtual shadow map.

- **`Humanoid::bind_from_vrm(&VrmExtract)`** — bridges the VRM
  camelCase naming (`leftUpperArm`) to the engine's snake_case
  [`HumanoidBone`] (`left_upper_arm`) and bulk-binds every known
  bone in one call. Unknown bones are skipped (= forward
  compatible).

- **Android JNI wrapper scaffold** — `mobile::AliceGameEngineHandle`
  + `alice_ge_create` / `alice_ge_tick` / `alice_ge_touch` /
  `alice_ge_destroy` (`#[unsafe(no_mangle)] extern "C"`) so the
  Java side can store an opaque pointer + dispatch frame ticks +
  touch events. ABI is now frozen; real method bodies land in a
  follow-up PR without breaking the Java wrapper.

### v0.7 wave 5 — production drivers (residual gap)

Closes the four "scaffold あり / driver 未着" items left over from
Wave 4.

- **TLAS interior refit driver** —
  `Bvh::levels_bottom_up()` returns node indices grouped by tree
  level (leaves first, root last) for the GPU dispatcher.
  `shader::GPU_BVH_INTERIOR_REFIT_COMPUTE_WGSL` unions each interior
  node's children bounds (one workgroup invocation per node in the
  current level). The bottom-up dispatch sequence is now a one-loop
  driver: iterate over `levels_bottom_up()` and dispatch
  `gpu_bvh_interior_refit_compute` per level.

- **Cubemap sky render driver** —
  `CubemapCaptureTargets::render_sky_to_faces(device, queue,
  atmosphere)` builds a full wgpu render pipeline against
  `CUBEMAP_SKY_FRAGMENT_WGSL`, allocates per-face uniform buffers
  (= inverse view-projection + sun + horizon / zenith colors), and
  submits a fullscreen-triangle draw into every face. The probe is
  now populated with the procedural sky in one call.

- **VRM full extract** — `parse_vrm_full(json) → VrmExtract` now
  returns the full humanoid bone binding list and expression preset
  weights, not just the meta block. Includes `VrmBoneBinding`
  (`bone_name`, `node_index`) + `VrmExpressionBinding` (`preset`,
  `weight`) and gracefully handles VRMs that omit either section.

- **`virtual_shadow` GPU pipeline** —
  `VirtualShadowGpu::new(device, atlas_pages_per_side, page_size)`
  allocates a `Depth32Float` atlas texture + view + comparison
  sampler (= the residency that the existing
  `VirtualShadowMap` page table indexes into). `page_uv_offset`
  converts a `PhysicalPageHandle` into the atlas UV offset shader
  code reads from.

### v0.7 wave 4 — evaluation report follow-through

Closes the 10 residual items from the v0.6 evaluation report (E.
弱み / 残課題). Each item now ships at least scaffold + tests + doc.

- **Cubemap GPU full render** —
  `shader::CUBEMAP_SKY_FRAGMENT_WGSL` (naga-validated) renders the
  procedural sky into a cubemap face; combine with
  `env_probe::CubemapCaptureTargets` for a real dynamic IBL probe.

- **iOS / Android library binaries** — `Cargo.toml` `[lib]
  crate-type = ["rlib", "staticlib", "cdylib"]` now produces
  `.rlib` + `.a` + `.dylib` from one `cargo build`. Verified locally
  on macOS aarch64 (= 3 artefacts in `target/release/`).

- **Editor websocket UI** — `templates/editor_ui/index.html`
  ships an embedded browser editor (connect / hello / snapshot /
  undo / redo / translate / rename / hide) and
  `editor_server_demo` serves it at `http://127.0.0.1:8088/`.

- **GPU compute light culling demo** —
  `templates/gpu_compute_light_culling_demo.rs` dispatches the
  tiled-light compute shader on a real GPU device. Verified on Apple
  M3 (4 lights, 240/240 tiles covered).

- **TLAS/BLAS GPU scaffold** — `shader::GPU_BVH_REFIT_COMPUTE_WGSL`
  (naga-validated) implements the leaf-refit pass for the existing
  CPU-built `Bvh`; the bottom-up interior refit driver lands in a
  follow-up PR.

- **Asset I/O extension** — `asset::parse_vrm_json` (VRM 1.x meta
  block), `asset::parse_fbx_header` (Kaydara FBX binary magic +
  version), `asset::is_usda` (`#usda` ASCII recogniser) — scaffold
  recognisers so importers can branch.

- **Multi-platform CI** — `.github/workflows/ci.yml` test job runs
  on a `[ubuntu-latest, macos-latest, windows-latest]` matrix.

- **Procedural animation** — new `cloth` module (mass-spring grid
  with Verlet + length constraint + wind) and `soft_body` module
  (3-axis lattice with pin support). 13 unit tests.

- **TUTORIAL.md** — five-step getting-started covering install /
  LLM NPC / SDF+mesh scene / RPG battle / editor websocket.

- **`virtual_shadow` scaffold** — `VirtualShadowMap` page allocator
  (UE5-style) with `allocate` / `release` / `lookup`. 6 unit tests.

### v0.7 wave 3 — 4-region production wiring

- **Editor websocket server demo** — new `editor_server` feature
  (axum 0.7 + tokio macros / rt-multi-thread) + `templates/
  editor_server_demo.rs` runs an axum server on `127.0.0.1:8088`
  with `/ws` handling JSON-encoded `EditorClientMessage` frames via
  `dispatch_client_message`. Shared scene + editor behind
  `tokio::sync::Mutex` for multi-client safety.

- **Cubemap GPU render driver** —
  `CubemapCaptureTargets::clear_all_faces(device, queue, color)`:
  smallest "render driver" that submits 6 clear-only passes against
  the 6 face views, proving the wiring before the engine plugs in
  its real deferred render. Production code swaps the clear for the
  6-face deferred render.

- **Mobile CI smoke** — `.github/workflows/ci.yml` gains a new
  `mobile-build` job on `macos-latest` that runs `cargo check
  --target aarch64-apple-ios` + `--target aarch64-linux-android`
  with `--no-default-features` so iOS / Android cross builds are
  validated on every PR.

- **GPU compute headless demo** — new `templates/gpu_compute_demo.rs`
  drives the DDGI update compute shader end-to-end on a real GPU
  via pollster + wgpu Instance/Adapter/Device, dispatches via
  `dispatch_compute_once`-style flow, reads back the irradiance
  buffer, and verifies the mean matches the input samples (= 0.7).
  Verified on Apple M3 (Metal). Falls back to a graceful skip
  message when no compatible adapter is available.

### v0.7 wave 2 — 4-region depth

- **`editor`** undo/redo wired through — `Editor::undo` /
  `Editor::redo` mutate the scene, push/pop the inverse on the
  appropriate stack, and a new `apply` clears the redo stack
  per the standard editor convention. New `EditorCommand::RemoveNode`
  variant + post-execute `patch_inverse_for_add` so `AddNode` /
  `RemoveNode` round-trip with the correct node id.

- **`editor`** websocket / MCP protocol enums — `EditorClientMessage`
  (`Hello` / `Apply` / `Undo` / `Redo` / `Snapshot`),
  `EditorServerMessage` (`Welcome` / `Outcome` / `Snapshot` /
  `Error`), `EDITOR_PROTOCOL_VERSION = 1`, `dispatch_client_message`
  pure-function dispatcher. Ready for both axum websocket transports
  and MCP `tools/call` adapters in a follow-up PR.

- **`gpu`** compute helpers — `GpuContext::create_storage_buffer`,
  `create_empty_storage_buffer`, and `dispatch_compute_once`
  (one-shot compute submit + readback) so module-side `*Gpu`
  pipelines can be exercised from unit tests / offline tools without
  every caller duplicating the encoder + map_async boilerplate.

- **`env_probe`** GPU cubemap targets — `CubemapFaceCamera` +
  `cubemap_face_cameras(position, near, far)` + (under feature
  `gpu`) `CubemapCaptureTargets::new(device, ...)` which allocates a
  6-layer `Rgba16Float` cube texture, the cube-array view, and one
  face-level view per face so the existing deferred renderer can run
  6 face passes into the same target.

- **`mobile`** target descriptor — `MobileTarget` enum (Ios /
  Android / Other), `MobileTarget::current()` resolves at compile
  time from `cfg(target_os)`, plus `mobile_build_hints()` and stub
  `android` / `ios` submodules (= placeholders for platform glue).

### v0.7 wave 1 — 4-region expansion

- **GPU compute shaders** — `LIGHT_CULLING_COMPUTE_WGSL`
  + `DDGI_UPDATE_COMPUTE_WGSL` const (naga-validated, builtin cache
  10 → 12). Per-module wgpu pipeline scaffolds:
  `light_culling::TiledLightCullerGpu` (= 4-binding compute pipeline,
  `workgroup_count_x(light_count)` helper) and
  `ddgi::DdgiVolumeGpu` (= 3-binding compute pipeline, one workgroup
  per probe, 8×8 threads). CPU implementations stay as the reference
  / fallback.

- **`env_probe`** new helpers — `cubemap_face_views(position)` returns
  the six standard cube-face view matrices; `capture_sky_to_cubemap(
  resolution, atmosphere)` rasterises [`sky::sky_color`] into a fresh
  [`Cubemap`] so probes can be seeded without the full GPU 6-face
  capture pass landing yet.

- **`mobile`** new module — `TouchPhase` / `TouchEvent` / `ScreenMetrics`
  + `TouchCamera` (= single-finger orbit, two-finger pinch zoom,
  device-independent units). Renderer-agnostic so iOS / Android / web
  shells can forward platform touches with no extra glue.

- **`editor`** new module — `EditorCommand` (Add / Hide / Show /
  Translate / SetScale / SetRotation / Rename), `Editor::apply`
  mutates a [`SceneGraph`] and records the inverse on
  `EditorHistory` (capacity-bounded). JSON round-trip ready, designed
  to be the receiving end of the MCP server's `editor.apply` tool and
  a future websocket transport for browser editors.

- **`gpu_bvh`** — CPU-side BVH + Morton-code radix sort. `Aabb`
  (union / centre / surface_area), `morton3_unit(xyz)` (30-bit
  Z-curve code in unit cube), `radix_sort_u32_pairs` (stable LSD
  3-pass × 11-bit, payload-preserving), `Bvh::build(aabbs, leaf_size)`
  (Morton-sorted, median-split top-down build). Same radix sort
  feeds Gaussian splat tile bins and particle / collision broadphase.
  Demo: `cargo run --example gpu_bvh_demo`.

- **`ddgi`** — Dynamic Diffuse Global Illumination (Majercik et al.
  2019). `DdgiConfig` (grid / spacing / resolution / hysteresis),
  `DdgiVolume::update_probe_irradiance` (low-pass filter blending),
  `sample_irradiance(world, dir)` (trilinear 8-probe blend, octahedral
  direction lookup, world-volume bounds check). `dir_to_oct` /
  `oct_to_dir` octahedral encoding utilities. Demo:
  `cargo run --example ddgi_demo` (warm-interior / cool-exterior
  probe volume queried at four world positions).

- **`gaussian_splat`** — 3D Gaussian Splatting (Kerbl et al. 2023)
  CPU data + per-frame projection. `Splat` (position / anisotropic
  scale / rotation / colour / opacity / SH band-1 coefficients),
  `Splat::isotropic` constructor, `GaussianCloud::prepare_frame(view,
  projection)` does frustum culling + screen-space projection +
  back-to-front depth sort. `evaluate_sh_band1(coeffs, view_dir)` for
  view-dependent colour. Tile-blending shader lives in a future PR.
  Demo: `cargo run --example gaussian_splat_demo` (200 random splats
  projected and depth-sorted in <1 ms).

- **`humanoid`** — VRM 1.0-style humanoid skeleton mapping +
  expression channels. `HumanoidBone` enum (25 canonical VRM bones),
  `Humanoid::bind` / `get` / `meets_required` / `missing_required`,
  `ExpressionChannel` (5 visemes + 7 emotion presets + `Custom`),
  `ExpressionSet::set` / `weight` / `remove` / `reset` /
  `set_visemes` lip-sync helper. Renderer-agnostic — owns mappings
  and weights, not transforms. Demo:
  `cargo run --example humanoid_demo` (4-frame lip-sync + blink +
  happy overlay).

- **`volumetric_clouds`** — Raymarched volumetric cloud module
  (Horizon Zero Dawn / Wicked Engine style). `VolumetricCloudConfig`
  (coverage / density / wind / altitude band / step count / sun),
  `cloud_density(world_pos, time, config)` (FBM base + detail erosion
  + height window), `march_cloud_ray(origin, dir, time, config) →
  CloudRayResult` (Beer's-law transmittance + HG scattering). Demo:
  `cargo run --example volumetric_clouds_demo` (ASCII sky at three
  coverage levels + wind advection).

- **`hair`** — CPU hair / grass strand simulator. `HairConfig`
  (segments / length / wind_strength / gravity / stiffness / LOD),
  `HairSystem::add_strand` + `simulate(dt, wind)` does Verlet
  integration with a length constraint, per-strand seed jitter, and
  LOD cutoff. Demo: `cargo run --example hair_demo` (64 grass blades
  swayed by a constant wind).

- **`env_probe`** — Environment probe / IBL data + prefilter math.
  `EnvProbeData` (scene-graph payload), `Cubemap` (6-face RGBA32F,
  direction sampling, bilinear), `prefilter_irradiance` (cosine
  convolution → diffuse IBL), `prefilter_radiance` (Phong-style mip
  chain → specular IBL split-sum), `PrefilteredEnvProbe` bundle.
  `NodeKind::EnvProbe` + `SceneGraph::env_probes()` collector. WGSL
  `IBL_LOOKUP_WGSL` helper for shader-side cubemap sampling, naga-
  validated. Built-in shader cache now reports 10 entries.

- **`ocean`** — Tessendorf-style FFT ocean simulator (Wicked-inspired
  `wiOcean`). `OceanConfig` (grid_size / patch_size / wind / amplitude /
  gravity), `OceanSimulator::simulate(time) → OceanFrame` with height
  field + central-difference normals. **No external dependencies**:
  ships a self-contained Cooley-Tukey radix-2 IFFT, Box-Muller
  Gaussian noise from a deterministic 64-bit hash. 32×32 grid runs in
  ~0.5 ms / frame on Apple Silicon. Demo:
  `cargo run --example ocean_demo` (ASCII heightmap at four time steps).

- **`light_culling`** (feature `gpu`) — Tiled (Forward+ style) CPU-side
  light culler. `LightCullingConfig` (tile_size / max_lights_per_tile),
  `TiledLightCuller::cull(lights, view, proj) → TileLightList` returns
  per-tile point/spot light index lists + a separate directional list.
  Per-tile overflow drops the farthest lights (distance priority).
  Demo: `cargo run --example light_culling_demo --features gpu` (128
  point lights + 1 directional over 1920×1080, 16-px tiles).

- **`shader`** — `TILED_LIGHTING_FRAGMENT_WGSL` const added (storage-
  buffer-based per-tile light index lookup, naga-validated). Built-in
  shader cache now reports 9 entries.

- **`jobs`** — Fork-join job system (Wicked-inspired `wiJobSystem`).
  `JobContext` (Mutex+Condvar pending counter, optional parent for
  nesting), `JobArgs` (job_index / group_id / group_index), top-level
  `execute` / `dispatch` / `wait`. Dedicated `rayon::ThreadPool`
  (isolated from the global pool used by `sdf::marching_cubes_parallel`).
  Panic-safe via RAII `JobGuard` so `wait` always unblocks. Example:
  `cargo run --example job_system_demo` (256 fork-joined "particle" jobs
  + 2 "asset" jobs, single parent `wait` covers both stages).

### Scene graph + renderer integration

- `NodeKind::Decal(DecalData)` — decals are first-class scene graph
  nodes; their OBB extents come from `local_transform.scale`.
- `SceneGraph::decals()` collector + `local_aabb` arm for the unit OBB.
- `FrameData` gains `decal_draws: Vec<DecalDraw>`, collected per frame
  with pre-computed inverse world matrices for shader use.
- `RenderPass::Decal` inserted between `GBuffer` and `DeferredLighting`
  in `Renderer::active_passes()`; `DrawStats.decal_nodes`,
  `PipelineState.decal_pass_enabled` added.

### Shaders

- `DECAL_VERTEX_WGSL` + `DECAL_FRAGMENT_WGSL` — depth-reconstruct OBB
  projection with branchless blend mode dispatch matching
  `DecalBlendMode::shader_id`. Both naga-validated in unit tests. Built-
  in shader cache now reports 8 entries (was 6).

### Example

- `cargo run --example decal_demo` — five decals (bullet hole, blood,
  graffiti, sign, glowing rune) projected onto a wall mesh and SDF
  floor, headless.

## [0.6.0] - 2026-06-11

Major content release: turn-based RPG, 3D action combat, hierarchical
pathfinding, HD-2D post-process, multiplayer scaffolding, and 14 no-code
event commands. 793 lib tests / 1,007 with `full` features.

### New modules

- **`battle`** — `TurnBattleRunner` with speed-ordered execution,
  `Attack` / `Defend` / `Flee` / `UseAbility` / `Move`, `BattleAi` trait,
  `RandomAi`, `GridCell` + Chebyshev attack range.
- **`action_combat`** — `Hitbox` / `Hurtbox` (sphere + capsule),
  `resolve_hits`, `ComboSystem` with input window, `LockOn` cone,
  `HitStop`.
- **`hd2d_postfx`** — `Sprite3D` billboard + WGSL templates for
  `hd2d_sprite`, `ssgi`, `smaa`. naga-validated + GPU-loaded on Mac Metal.

### Scripting

- 13 serializable `EventCommand`s — `Message` / `ChangeAttr` / `Wait` /
  `Branch` / `GiveItem` / `BeginBattle` / `Choice` / `SetVar` / `IfVar` /
  `SetSwitch` / `HasItem` / `TakeItem` / `MapTransition`.
- 5 advanced flow commands — `Cutscene` (multi-line dialogue),
  `Parallel`, `Repeat`, `LoopUntil`, `LlmDialogue` (LLM-backed NPC).
- `EventScriptDef` JSON form for no-code editors / hot reload.

### Bridge

- New `bridge::WorldProvider` trait — themed-world plug-in (zones,
  weather, camera, teleport).
- `network::LoopbackTransport` implementing `bridge::NetworkTransport`,
  driving the new `multiplayer_battle` example.

### Existing modules — additions

- **`animation`** — 2-bone analytic IK solver, `BlendTree1D`.
- **`audio`** — `MusicTrack` cross-fade BGM controller, `ReverbZone` with
  4 presets (outdoor / room / cavern / underwater).
- **`navmesh`** — Grid → NavMesh auto-generation, hierarchical A* with
  cluster planning.
- **`particle`** — Curl-noise force field, `TrailEmitter` with `max_len`.

### Examples

- `rpg` — full opening / choice / battle / reward flow.
- `multiplayer_battle` — two peers over `LoopbackTransport` driving one
  `TurnBattleRunner`.
- `visual_novel` — branching dialogue + LLM line + heroine route, all
  via `EventScript`.
- `fps_combat` — `LockOn` + hitscan + `HitStop`.
- `platformer_action` — sword hitbox + dash trail (Curl Noise) (requires
  `--features particles`).

### Quality

- clippy (pedantic + nursery): 0 lib warnings (style allows justified at
  the `lib.rs` top, see comments).
- 793 unit tests / 1,007 with `full` features. CI 7-in-a-row green.
- 6 WGSL shaders / pipelines verified end-to-end on Mac Metal (offscreen
  triangle readback passes — green pixel confirmed).
- New `tokio` dependency only in downstream consumers needing
  `AliceSyncTransport`; the engine crate itself stays dep-free of
  the ALICE-xxx stack.

## [0.5.0] - 2026-03-28

Initial public release. 31 modules, 17,932 lines, 688 tests.
Dual licensed: MIT + Commercial.

### Core
- **ECS** (1,781 lines, 107 tests): Generational arena, sparse-set ComponentStore, World, Scene, spatial hash grid broadphase
- **Scene Graph** (1,277 lines, 43 tests): Mesh+SDF hybrid NodeKind, hierarchical TRS, AABB3, frustum culling, reparenting, descendants query
- **Engine** (354 lines, 11 tests): System trait, fixed timestep (60Hz), interpolation alpha, configurable max steps
- **Math** (776 lines, 30 tests): Vec2/3/4, Mat4, Quat, Color, perspective + orthographic projection, sRGB conversion

### Rendering
- **GPU** (521 lines, 10 tests): wgpu Device/Queue/Surface, render_mesh(), render_clear(), vertex/index/uniform buffer creation, RGBA8 texture upload
- **Renderer** (773 lines, 25 tests): Deferred GBuffer (5 attachments), RenderGraph (Kahn topological sort), DebugRenderer (wireframe/AABB)
- **Shader** (439 lines, 15 tests): ShaderCache, 5 built-in WGSL shaders (GBuffer vertex/fragment, SDF raymarch, fullscreen vertex, deferred lighting)
- **Render Pipeline** (354 lines, 13 tests): FrameData scene extraction, MvpUniforms, MaterialUniforms, PipelineState
- **GPU Mesh** (280 lines, 9 tests): GpuMeshDesc, VertexLayout (Position3F/Normal3F/Uv2F/Color4F/Tangent4F), DrawCommand/DrawQueue with material sort
- **Texture** (400 lines, 18 tests): TextureAsset, mipmap level calculation, checkerboard generator, GpuTextureDesc, SamplerDesc
- **LOD** (264 lines, 13 tests): LodGroup, screen coverage calculation, batch LOD selection, pixel-size culling

### SDF
- **SDF** (1,112 lines, 37 tests): 7 primitives (Sphere/Box/Capsule/Cylinder/Torus/Plane/Cone), 6 boolean ops (Union/Intersection/Subtraction + smooth variants), full TRS transform, standard Marching Cubes (256-entry edge+triangle tables), sphere tracing, SDF sphere collider, normal estimation

### Physics
- **Physics3D** (696 lines, 32 tests): RigidBody with mass/restitution/friction, semi-implicit Euler integration, sweep-and-prune broadphase O(n log n), impulse-based contact resolution, linear/angular damping, sleeping/wake, torque, gravity
- **Collision** (333 lines, 10 tests): GJK convex intersection (ConvexHull/ConvexSphere), Indeterminate result for non-convergence, SDF-mesh hybrid narrowphase

### Audio
- **Audio** (975 lines, 39 tests): AudioBus with ping-pong buffer effects chain, static dispatch Effect enum (Attenuate/LowPass/HighPass/BandPass/Reverb), HRTF processor (ITD+ILD), AudioSource with PCM buffer playback + looping, spatial equal-power panning, AudioEngine.render() full pipeline, WAV export

### Animation
- **Animation** (650 lines, 32 tests): Keyframe (Linear/Step/CubicBezier interpolation), Track with binary search evaluation, AnimationClip with looping, AnimationPlayer (play/pause/stop/speed), StateMachine with timed transitions and blend factor

### Input
- **Input** (587 lines, 16 tests): Keyboard/Mouse/Gamepad with just_pressed/just_released tracking, ActionMap name-based binding, AxisSource (KeyPair/GamepadAxis/MouseX/Y/Scroll)
- **Window** (263 lines, 15 tests): WindowConfig, winit KeyCode mapping, FrameTimer with 60-sample smoothed FPS

### UI
- **UI** (951 lines, 30 tests): Retained-mode widget tree (Panel/Button/Label/TextInput/Checkbox/Slider/Image/ScrollArea/DropdownList/ProgressBar), Measure/Arrange layout (Vertical+Horizontal), UiTheme, FocusManager (tab order), message passing (BubbleUp/Direct routing), hit testing

### Navigation
- **NavMesh** (654 lines, 21 tests): NavMesh (vertex/triangle/neighbor), A* pathfinding, NavAgent waypoint following, SDF dynamic obstacle avoidance, crowd separation (RVO-style)

### Gameplay
- **Ability** (501 lines, 16 tests): Gameplay Ability System (UE5 GAS inspired) — Attribute/AttributeSet, GameplayEffect (Instant/Duration/Infinite), AttributeModifier (flat/multiply), Ability with cooldown+cost, AbilitySystem tick/activate
- **Scripting** (549 lines, 24 tests): EventBus (publish/subscribe), Timer/TimerManager (OneShot/Repeating), ScriptVars (typed variable storage)

### 2D
- **Scene2D** (532 lines, 21 tests): Sprite2D, TileMap (grid + world coordinate conversion), Aabb2, Body2D, 2D AABB collision detection, SDF2D circle test, Scene2D z-order rendering

### Asset & Import
- **Asset** (333 lines, 13 tests): OBJ parser (v/f with fan triangulation), glTF binary header parser, SDF JSON loader, asset type detection by extension
- **Import** (409 lines, 17 tests): Unity YAML scene parser (GameObject/Transform/MeshRenderer/Camera/Light), UE5 .uasset header parser, automatic format detection, unity_to_node() ALICE conversion
- **Resource** (309 lines, 12 tests): Async resource manager with Pending/Ready/Failed states, ref counting, path-based lookup

### Infrastructure
- **App** (715 lines, 13 tests): `run_windowed()` with winit ApplicationHandler (keyboard/mouse/resize), HeadlessRunner for testing, WAV audio export
- **Camera Controller** (322 lines, 19 tests): FPS camera (WASD+mouse look, pitch clamp), Orbit camera (rotate/zoom/pan)
- **Query** (293 lines, 11 tests): Typed ECS queries (query2/query3), filter_with/filter_without, SystemScheduler (priority-ordered)
- **Particle** (432 lines, 16 tests): ParticleEmitter (Point/Sphere/Box/Cone shapes), gravity, color/size interpolation, LCG RNG

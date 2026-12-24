# ALICE-GameEngine

**v0.7.0** — メッシュ + SDF ハイブリッドゲームエンジン (Rust 製)。44 モジュール、
**793 lib テスト** (default) / **1,007** (full features)、wgpu deferred renderer
(Vulkan / Metal / DX12 / WebGPU)、ターン制 RPG ランタイム、3D アクション戦闘、
ノーコードイベントスクリプト、階層 A* 経路探索、HD-2D 後処理 (naga 検証 +
Mac Metal で offscreen draw 確認済)。

[English](README.md) · [Changelog](CHANGELOG.md)

## インストール

```toml
# Cargo.toml
[dependencies]
alice-game-engine = "0.7"

# レンダラ + ウィンドウ + 全部入りで使うなら:
alice-game-engine = { version = "0.7", features = ["full"] }
```

機能フラグでコンパイル対象を選択:

| Feature | 内容 |
|---------|------|
| (default) | ECS、シーングラフ、math、scripting、battle、action_combat、animation、ability、navmesh stub |
| `window` | winit ウィンドウ + wgpu レンダループ (`gpu` 自動有効) |
| `gpu` | wgpu device + シェーダパイプライン |
| `sdf` | SDF プリミティブ + Marching Cubes |
| `audio` | HRTF + bus 効果 + MusicTrack / ReverbZone |
| `ui` | retained-mode ウィジェット |
| `particles` | CPU emitter + Curl Noise + TrailEmitter |
| `navmesh` | A*、階層 A*、grid → NavMesh |
| `full` | 上記すべて |
| `ffi` / `python` / `godot` | FFI bindings |

## 主な機能

- **ハイブリッドシーングラフ** — メッシュと SDF ボリュームを同じツリーに混在
- **wgpu Deferred レンダラー** — GBuffer、RenderGraph、debug overlay
- **剛体物理** は ALICE-Physics に委譲 (`physics` feature、決定論的な固定小数点)
- **HRTF オーディオ** バス効果、`MusicTrack` BGM cross-fade、`ReverbZone`
- **ターン制 RPG ランタイム** — `TurnBattleRunner` (速度順、grid 位置 +
  攻撃射程) + 13 種の serializable `EventCommand` + 高度フロー 5 種
  (Cutscene/Parallel/Repeat/LoopUntil/LlmDialogue) + `EventScriptDef` JSON
- **3D アクション戦闘** — `Hitbox` / `Hurtbox` (sphere + capsule)、
  `ComboSystem` 入力ウィンドウ、`LockOn` (cone)、`HitStop` (Sekiro/DMC 風)
- **アニメーション** — Keyframe、`StateMachine`、`BlendTree1D`、2-bone IK
- **経路探索** — A*、**階層 A***、grid → NavMesh 自動生成
- **パーティクル** — CPU emitter + **Curl Noise 力場** + `TrailEmitter`
- **HD-2D / post-process** — `Sprite3D` billboard + WGSL テンプレート
  (pbr-sprite、**SSGI** 16 sample、**SMAA**、すべて naga validated)
- **マルチプレイ基盤** — `LoopbackTransport` で `bridge::NetworkTransport`
  を実装、`examples/multiplayer_battle` で demo
- **`bridge::*` trait** — ALICE-SDF, ALICE-Physics, ALICE-Audio, ALICE-Text
  等を差し替え可能な抽象境界で接続
- **XR レイヤー** (Pure-Rust、openxr 依存なし) MockProvider + StereoWindow

## クイックスタート

### 5 行で headless ゲーム

```rust
use alice_game_engine::easy::*;

let mut game = GameBuilder::new("My Game").build();
game.add_camera();
game.add_cube(0.0, 1.0, -5.0);
game.add_sphere_sdf(3.0, 0.0, 0.0, 1.0);
game.add_light(0.0, 10.0, 0.0);
game.run_headless(300);
```

### コピペで動くミニ RPG ターン

```rust
use alice_game_engine::ability::{Attribute, AttributeSet};
use alice_game_engine::battle::{
    BattleAction, BattleCommand, BattleResult, Battler, Party, RandomAi, Team,
    TurnBattleRunner,
};

fn battler(name: &str, hp: f32, atk: f32, spd: f32, team: Team) -> Battler {
    let mut a = AttributeSet::new();
    a.add(Attribute::new("hp", hp, 0.0, hp));
    a.add(Attribute::new("atk", atk, 0.0, 999.0));
    a.add(Attribute::new("def", 0.0, 0.0, 999.0));
    a.add(Attribute::new("speed", spd, 0.0, 999.0));
    Battler::new(name, a, team)
}

fn main() {
    let allies = Party::new(vec![battler("勇者", 60.0, 12.0, 10.0, Team::Ally)]);
    let enemies = Party::new(vec![battler("スライム", 25.0, 4.0, 4.0, Team::Enemy)]);
    let mut runner = TurnBattleRunner::new(allies, enemies);
    let mut ai = RandomAi::new(1);

    while runner.result() == BattleResult::Ongoing {
        let cmds = vec![BattleCommand {
            actor_idx: 0,
            action: BattleAction::Attack { target_idx: 0 },
        }];
        runner.run_turn(cmds, &mut ai);
    }
    assert_eq!(runner.result(), BattleResult::Win);
}
```

### prelude で全型一括インポート

```rust
use alice_game_engine::prelude::*;
```

## サンプル — すぐ動く 8 種

```bash
cargo run --example rpg                # ターン制: NPC 選択 → 戦闘 → 報酬
cargo run --example multiplayer_battle # LoopbackTransport で 2 peer 同期
cargo run --example visual_novel       # EventScript ベース分岐ストーリー
cargo run --example fps_combat         # LockOn + hitscan + HitStop
cargo run --example platformer_action --features particles
                                       # 剣の Hitbox + Curl Noise dash trail
cargo run --example spinning_cube --features full
cargo run --example physics_sandbox --features physics
```

各 example は 1 画面に収まる短さ。`templates/<name>.rs` をコピーして
`Cargo.toml` の `[[example]]` を別名にすれば新プロジェクトの土台に。

## レシピ集 — よく使う書き方

### ノーコード EventScript を実行

```rust
use alice_game_engine::scripting::*;
use alice_game_engine::ability::AttributeSet;

let mut script = EventScript::new();
script.push(Box::new(MessageCommand::new("長老", "ようこそ。")));
script.push(Box::new(ChoiceCommand::pick(
    "依頼を受ける?",
    vec!["はい".into(), "いいえ".into()],
    "answer", 0,
)));
script.push(Box::new(IfVarCommand::new(
    "answer", Comparison::Eq, 0,
    Box::new(GiveItemCommand::new("compass", 1)),
    Box::new(MessageCommand::new("長老", "また今度ね。")),
)));

let mut vars = ScriptVars::new();
let mut attrs = AttributeSet::new();
let mut log = Vec::new();
while !script.is_done() {
    let mut ctx = EventContext { vars: &mut vars, attrs: Some(&mut attrs),
        log: &mut log, elapsed_ticks: 0 };
    script.step(&mut ctx);
}
```

### クエストを JSON 化 (エディタ / hot reload 用)

```rust
use alice_game_engine::scripting::{EventCommandDef, EventScriptDef};

let def = EventScriptDef { commands: vec![
    EventCommandDef::Message { speaker: "Lyra".into(), text: "ようこそ。".into() },
    EventCommandDef::GiveItem { item: "compass".into(), count: 1 },
]};
let json = def.to_json().unwrap();
let parsed = EventScriptDef::from_json(&json).unwrap();
let mut script = parsed.build();   // すぐ step() 可能
```

### カスタム世界 (`WorldProvider`) を engine に注入

```rust
use alice_game_engine::bridge::{WorldProvider, WorldEnvironment, ZoneId,
                                 SpawnPose, TeleportResult};
use alice_game_engine::engine::EngineContext;
use alice_game_engine::math::Vec3;

struct MyWorld { pos: Vec3, day: f32 }
impl WorldProvider for MyWorld {
    fn step(&mut self, dt: f32) { self.day = (self.day + dt * 0.01).fract(); }
    fn camera_position(&self) -> Vec3 { self.pos }
    fn camera_yaw(&self) -> f32 { 0.0 }
    fn camera_pitch(&self) -> f32 { 0.0 }
    fn look_delta(&mut self, _: f32, _: f32) {}
    fn move_intent(&mut self, dir: Vec3, _: bool) { self.pos = self.pos + dir; }
    fn environment(&self) -> WorldEnvironment {
        WorldEnvironment { day_phase: self.day, ..Default::default() }
    }
    fn current_zone(&self) -> ZoneId { ZoneId(0) }
    fn zone_spawn(&self, _: ZoneId) -> Option<SpawnPose> { None }
    fn teleport_to(&mut self, _: ZoneId) -> TeleportResult { TeleportResult::Started }
}

let mut ctx = EngineContext::default();
ctx.set_world_provider(Box::new(MyWorld { pos: Vec3::ZERO, day: 0.0 }));
```

### 3D アクション戦闘の打撃フィードバック

```rust
use alice_game_engine::action_combat::{
    resolve_hits, ColliderShape, HitStop, Hitbox, Hurtbox,
};
use alice_game_engine::math::Vec3;

let mut hits = vec![{
    let mut h = Hitbox::new(1, 100,
        ColliderShape::Sphere { center: Vec3::ZERO, radius: 1.0 },
        "heavy_swipe");
    h.damage = 22.0;
    h.hitstop_frames = 4;  // 打撃の "重さ" 演出
    h
}];
let mut hurts = vec![Hurtbox::new(2, 200,
    ColliderShape::Sphere { center: Vec3::new(0.5, 0.0, 0.0), radius: 1.0 })];

let events = resolve_hits(&mut hits, &mut hurts);
let mut hit_stop = HitStop::default();
hit_stop.trigger(events.iter().map(|e| e.hitstop_frames).max().unwrap_or(0));
// hit_stop.is_active() が true の間、hit_stop.time_scale() == 0.0 で sim 凍結
```

### マルチプレイ (`NetworkTransport` 経由)

```rust
use alice_game_engine::network::LoopbackTransport;
use alice_game_engine::bridge::NetworkTransport;

let (mut host, mut client) = LoopbackTransport::pair(1, 2);
client.send_to(1, b"hello host").unwrap();
let inbox = host.recv();
assert_eq!(inbox[0].1, b"hello host".to_vec());
```

## ウィンドウ表示

```bash
cargo run --example spinning_cube --features full
```

wgpu でカラフルなキューブが回転するウィンドウが開きます。Escで終了。

## ターン制 RPG

RPG スターターテンプレートを example として登録済み (`templates/rpg.rs`):

```bash
cargo run --example rpg
```

実行結果 (抜粋):

```
Elder: Welcome, traveler. A slime has made the cave its home.
CHOICE: Will you help us?
  (1) Accept  (2) Decline
> Accept
[switch quest_active = true]
[Battle begins: cave_slime]

=== Battle: Hero vs Slime ===
  Hero attacks Slime for 13 damage. (12 HP left)
  Slime attacks Hero for 2 damage. (58 HP left)
  Hero attacks Slime for 13 damage. (0 HP left)
  Slime is defeated!

Elder: Take this potion.
[has_item potion >= 2 ? true]
```

テンプレートは 3 層を組み合わせます:

1. **`battle::TurnBattleRunner`** — 速度順ターンループ。`Attack /
   UseAbility / Defend / Flee` アクション、`BattleAi` trait、デフォルトの
   `RandomAi` を用意
2. **`scripting::EventScript`** — `EventCommand` のシーケンス。13 種類:
   `Message`, `ChangeAttr`, `Wait`, `Branch`, `GiveItem`, `BeginBattle`,
   `Choice`, `SetVar`, `IfVar`, `SetSwitch`, `HasItem`, `TakeItem`,
   `MapTransition`、加えて高度フロー制御 `Cutscene`, `Parallel`,
   `Repeat`, `LoopUntil`, `LlmDialogue` (LLM 連動 NPC 会話)
3. **`ability::AbilitySystem`** — UE5 GAS インスパイアの属性、効果、
   クールダウン

世界 (ステージ) はエンジン外から `EngineContext::set_world_provider` +
`bridge::WorldProvider` trait 経由で差し込みます。1 度実装すれば、戦闘 +
イベントランタイムを任意の世界観で再利用できます。

```rust
use alice_game_engine::app::{run_windowed, AppCallbacks};
use alice_game_engine::engine::{EngineConfig, EngineContext};
use alice_game_engine::math::{Quat, Vec3};
use alice_game_engine::scene_graph::*;
use alice_game_engine::window::WindowConfig;

struct MyGame;

impl AppCallbacks for MyGame {
    fn init(&mut self, ctx: &mut EngineContext) {
        ctx.scene.add(Node::new("camera", NodeKind::Camera(CameraData::default())));
        ctx.scene.add(Node::new("cube", NodeKind::Mesh(MeshData::default())));
        ctx.scene.add(Node::new("sphere", NodeKind::Sdf(SdfData {
            sdf_json: r#"{"Primitive":{"Sphere":{"radius":1.0}}}"#.to_string(),
            half_extents: Vec3::ONE,
            generate_collider: true,
        })));
    }

    fn update(&mut self, ctx: &mut EngineContext, _dt: f32) {
        let t = ctx.time.total_seconds as f32;
        if let Some(node) = ctx.scene.get_mut(NodeId(1)) {
            node.local_transform.rotation = Quat::from_axis_angle(Vec3::Y, t);
        }
    }
}

fn main() {
    run_windowed(WindowConfig::default(), EngineConfig::default(), Box::new(MyGame)).unwrap();
}
```

## マルチプレイ

```bash
cargo run --example multiplayer_battle
```

2 peer の `LoopbackTransport` (in-memory) で host + client が同じ
`TurnBattleRunner` を協調動作させるサンプル。本番では `bridge::NetworkTransport`
を ALICE-Sync や WebRTC バックエンドに差し替え可能。

## 3D アクション戦闘

リアルタイム character-action ゲーム (DMC / Souls / Sekiro 系) 向け:

```rust
use alice_game_engine::action_combat::{
    ColliderShape, HitStop, Hitbox, Hurtbox, LockOn, LockOnCandidate, resolve_hits,
};
use alice_game_engine::math::Vec3;

let mut hits = vec![{
    let mut h = Hitbox::new(1, 100, ColliderShape::Sphere {
        center: Vec3::new(0.0, 0.0, 0.0), radius: 1.0,
    }, "heavy_swipe");
    h.damage = 22.0;
    h.hitstop_frames = 4;  // 4 frame freeze on impact (Sekiro 風)
    h
}];
let mut hurts = vec![Hurtbox::new(2, 200, ColliderShape::Sphere {
    center: Vec3::new(0.5, 0.0, 0.0), radius: 1.0,
})];

let events = resolve_hits(&mut hits, &mut hurts);

// HitStop で打撃の重さを演出
let mut hs = HitStop::default();
hs.trigger(events.iter().map(|e| e.hitstop_frames).max().unwrap_or(0));
// hs.is_active() の間は hs.time_scale() == 0.0 で update を凍結

// LockOn は cone 内のターゲットを自動選択
let mut lock = LockOn::new(15.0, 0.6 /* ~34° 半角 */);
let cands = vec![LockOnCandidate { entity: 200, position: Vec3::new(0.0, 0.0, 5.0) }];
let target = lock.acquire(Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), &cands);
```

## アーキテクチャ

```
                    +-----------+
                    |  app.rs   |  winit イベントループ + wgpu 描画
                    +-----+-----+
                          |
                    +-----+-----+
                    | engine.rs |  System trait、固定タイムステップ (60Hz物理)
                    +-----+-----+
                          |
        +---------+-------+-------+---------+
        |         |       |       |         |
   scene_graph  ecs   physics3d  audio   input
   (メッシュ+SDF) (SoA) (ALICE-Physics) (HRTF) (ActionMap)
        |                 |
   +----+----+      broadphase
   |         |      (動的 AABB tree)
 renderer   sdf         |
 (wgpu)   (MC+Rayon)   fix128
                        (128bit精度)
```

## モジュール一覧 (44)

| モジュール | 行数 | テスト | 説明 |
|-----------|-----:|------:|------|
| ecs | 1,872 | 107 | SoA スパースセット ECS、空間ハッシュグリッド broadphase |
| scene_graph | 1,277 | 43 | メッシュ+SDFハイブリッドノードツリー、AABB3、フラスタムカリング |
| sdf | 1,243 | 39 | 7プリミティブ、6ブーリアン演算、正規MC (256テーブル)、Rayon並列MC、球トレース |
| audio | 1,240 | 47 | バスエフェクト (ピンポン)、HRTF、PCM再生、空間パンニング、WAVエクスポート、**MusicTrack** (BGM cross-fade)、**ReverbZone** (4 preset) |
| ui | 951 | 30 | 保持モードUI、水平/垂直レイアウト、フォーカス管理、テーマ |
| physics3d | 1,632 | 24 | ALICE-Physics への adapter (`physics` feature): 安定 handle、固定 step の accumulator、ダンピング、接触、joint、スリープ |
| math | 776 | 30 | Vec2/3/4、Mat4、Quat、Color、透視/正射影投影 |
| renderer | 773 | 25 | ディファードGBuffer、RenderGraph (Kahnトポソート)、DebugRenderer |
| app | 1,396 | 23 | `run_windowed()` (winit+wgpu、失敗は `Err` で返る)、`HeadlessRunner`、WAVエクスポート |
| navmesh | 960 | 27 | NavMesh、A*経路探索、SDF動的回避、群衆分離 (RVO)、**grid → NavMesh 自動生成**、**階層 A*** クラスタ計画 |
| animation | 950 | 42 | キーフレーム (Linear/Step/Cubic)、トラック、クリップ、ステートマシン、**2-bone IK ソルバ**、**BlendTree1D** |
| input | 587 | 16 | キーボード/マウス/ゲームパッド、ActionMap、軸バインディング |
| scripting | 2,140 | 68 | EventBus (Pub/Sub)、Timer/TimerManager、ScriptVars、13 種の EventCommand + 高度フロー (Cutscene/Parallel/Repeat/LoopUntil/LlmDialogue)、EventScript ランナー、**EventScriptDef** serialize 対応で no-code editor / hot reload 基盤 |
| scene2d | 532 | 21 | Sprite2D、TileMap、Aabb2、Body2D、Physics2D、Zオーダー |
| gpu | 521 | 10 | wgpu Device/Queue/Surface、render_mesh()、テクスチャアップロード |
| ability | 501 | 16 | ゲームプレイアビリティシステム (UE5 GAS風): 属性、エフェクト、クールダウン |
| battle | 950 | 19 | ターン制バトルランナー、Battler/Party/BattleAction (Attack/Defend/Flee/UseAbility/Move)、BattleAi trait + RandomAi、速度順実行、**GridCell** + Chebyshev 攻撃射程 |
| tactics_grid | 301 | 9 | 1 行ずつ前へ進む盤の移動範囲 (整数の地形 cost、通れない cell、予算内の到達 cell と経路、同じ cost の時の親は (y, x) が最小の隣) |
| action_combat | 600 | 14 | 3D アクション戦闘 — Hitbox/Hurtbox (sphere+capsule)、resolve_hits、ComboSystem 入力ウィンドウ、LockOn (cone)、HitStop |
| hd2d_postfx | 320 | 11 | Sprite3D billboard + WGSL シェーダ (hd2d_sprite/ssgi/smaa)、naga validated |
| scene_image | 506 | 4 | 画面の外の 1 枚を 1 回の呼び出しで描く: 不透明な部品・立った `Sprite3D`・先に上げた絵・camera を渡すと RGBA の行を返す (4 sample、validation と memory 不足の error は値で返る、描画と読み戻しの時間つき)、tests/scene_image.rs が ray caster と比べる |
| shader | 439 | 15 | ShaderCache、5つのビルトインWGSLシェーダー |
| particle | 720 | 22 | CPUエミッター、マルチシェイプ (Point/Sphere/Box/Cone)、重力、**Curl Noise 力場**、**TrailEmitter** (max-len cap 付き) |
| import | 409 | 17 | Unity YAMLシーンパーサー、UE5 .uassetヘッダー、フォーマット検出 |
| texture | 400 | 18 | TextureAsset、ミップマップ、チェッカーボード、GpuTextureDesc |
| fix128 | 353 | 19 | 128bit固定小数点 (i128, 40分数ビット)、Fix128Vec3、長時間精度 |
| render_pipeline | 354 | 13 | FrameData抽出、MvpUniforms、MaterialUniforms、PipelineState |
| engine | 354 | 11 | ゲームループ、System trait、固定タイムステップ、補間アルファ |
| asset | 336 | 13 | OBJパーサー、glTFヘッダー、SDF JSONローダー |
| collision | 348 | 14 | GJK / EPA と SDF-メッシュ narrowphase を ALICE-Physics に委譲 (`physics` feature) |
| camera_controller | 322 | 19 | FPSカメラ (WASD+マウス)、Orbitカメラ (回転/ズーム/パン) |
| resource | 309 | 12 | 非同期リソース管理、参照カウント |
| bridge | 642 | 12 | ALICE-xxx連携トレイト (`SdfEvaluator`/`CollisionProvider`/`AudioSampleProvider`/`WorldProvider`/`TextProcessor`/`AnimationProvider`/`NetworkTransport`/`SdfFontProvider` 等)、プラグインシステム |
| easy | 295 | 9 | GameBuilder + Game 高レベルAPI (5行ゲームセットアップ) |
| query | 293 | 11 | 型安全ECSクエリ (query2/3)、フィルター、SystemScheduler |
| gpu_mesh | 280 | 9 | GpuMeshDesc、VertexLayout、DrawCommand/DrawQueue |
| simd_eval | 268 | 8 | SIMD 8-wide SDF評価 (wide f32x8)、Vec3x8、バッチeval |
| lod | 264 | 13 | LODグループ選択、スクリーンカバレッジ、バッチカリング |
| window | 294 | 16 | WindowConfig、キーマッピング、FrameTimer |
| picture_window | 531 | 19 | 自分で描いた絵を出す窓 (`AppCallbacks::picture_size` / `picture`): byte はそのまま、最大の整数倍、mouse は絵の画素の座標、1 frame に押し 1 回、試験は tests/picture_window.rs |
| save_file | 263 | 9 | program が次に開くまで残す file (標準 library だけ): OS ごとの置き場 `data_dir`、書くのは 1 度に 1 つの program (`SaveDir::open` が錠を取る)、前の中身か新しい中身のどちらか丸ごとが残る置き換え、試験は tests/save_file.rs |
| **合計** | **22,300** | **793** | |

## 機能フラグ

| フラグ | 説明 |
|--------|------|
| `gpu` | wgpu ディファードレンダラー (Vulkan/Metal/DX12/WebGPU) |
| `window` | winit ウィンドウ + GPU (`gpu` を含む) |
| `sdf` | SDF評価、Marching Cubes、球トレース |
| `audio` | HRTF空間オーディオ、バスルーティング、エフェクト |
| `ui` | 保持モードUIウィジェットシステム |
| `particles` | パーティクルエミッター |
| `navmesh` | ナビメッシュ + A* + 群衆 |
| `ffi` | C/C++/C# FFIバインディング |
| `python` | Python (PyO3) バインディング |
| `godot` | Godot GDExtensionバインディング |
| `full` | 全ランタイム機能 (ffi/python/godot を除く) |

## FAQ

### `bridge::` audio provider が複数ある理由は?

`AudioSampleProvider` は engine の trait。ダウンストリームクレートが
**ALICE-Audio** (`gen_sine` / `gen_noise` で procedural BGM) や
**ALICE-Voice** (formant 合成のダイアログ) で実装できる。engine 本体は
依存しないので、必要な裏側だけ consumer crate が引いてくる構造。

### `bridge::WorldProvider` は本当に拡張ポイントとして使える?

はい。あなたの世界の camera / weather / zones / teleport を一度実装すれば
`EngineContext::set_world_provider(Box::new(...))` で注入し、戦闘 / event /
animation ランタイムをどんな世界観でも再利用できます。

### 新しい EventCommand を追加するには?

`EventCommand` trait (sync の `execute(&mut self, ctx) -> CommandStatus`)
を実装して `EventScript::push` するだけ。エディタ / hot reload 対応も
したい場合は `EventCommandDef` に variant 追加 + `into_command()` 配線。

### 本物のネットワークでマルチプレイするには?

`LoopbackTransport::pair` を別の `bridge::NetworkTransport` 実装に差し替え。
async transport は private tokio runtime で wrap して sync 化する設計
(ALICE-Sync 連携スケッチは `templates/multiplayer_battle.rs` 参照)。

## 品質

```bash
cargo test --features full        # 1,007 lib テスト
cargo clippy --lib -- -W clippy::all -W clippy::pedantic -W clippy::nursery
                                  # 0 lib warning (lib.rs の allow 一覧参照)
cargo fmt -- --check              # 0 差分
# GPU adapter があれば:
cargo test --features gpu -- --ignored gpu
                                  # 3 WGSL ロード + offscreen 描画検証
```

## ALICE Eco-System 連携

`bridge` モジュールで以下のトレイトを定義:

| トレイト | 接続先 (実例) |
|---------|---------------|
| `SdfEvaluator` | ALICE-SDF (`CompiledSdf`) |
| `CollisionProvider` | ALICE-Physics |
| `AudioSampleProvider` | ALICE-Audio デコーダー |
| `MeshProvider` | ALICE-SDF Marching Cubes 出力 |
| `ShaderTranspiler` | ALICE-SDF HLSL/GLSL トランスパイラ |
| `WorldProvider` | テーマ別ワールドバックエンド (ZoneId/Weather/Teleport) |
| `TextProcessor` | **ALICE-Text** (`AliceTextProcessor` adapter、自然言語ログ圧縮) |
| `AnimationProvider` | ALICE-Animation |
| `SkeletonProvider` | スケルタルアニメ provider |
| `SdfFontProvider` | ALICE-Font |
| `NetworkTransport` | ALICE-Sync 等のトランスポート |
| `StreamingProtocol` | ALICE-Streaming-Protocol |
| `UiRenderer` | カスタムUIレンダラー |
| `Plugin` | 任意の拡張プラグイン |

trait は engine 側に定義のみ、adapter 実装は下流クレートに置く設計
(`alice-game-engine` が ALICE-Text 等に直接依存しないため、各ゲームが
必要なバックエンドだけ選択可能)。

## ライセンス

`LicenseRef-Proprietary` 条文は [LICENSE-Proprietary](LICENSE-Proprietary)

Enquiries: https://extoria.co.jp/

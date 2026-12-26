# ImageJ-rs

[English](README.md)

ImageJ-rs は、ImageJ 1.54u を Rust で再現する開発中のプロジェクトです。 ImageJ に慣れた人が使いやすいウィンドウ構成と操作感を保ちながら、画像処理や計測結果をできるだけ一致させることを目指しています。[`original_imagej/`](original_imagej/) の Java 実装を仕様の基準とし、Rust の結果を自動テストで比較しています。

現時点では ImageJ や Fiji の完全な代替ではありません。配布用のリリースはまだなく、ソースからビルドします。

## デスクトップアプリを試す

新しい Rust ツールチェーン、Python 3、`zsh`、および `java`・`javac`・`jar` を含む JDK が必要です。現在のネイティブ開発・検証環境は macOS と JDK 27 です。Linux では Docker デスクトップ環境(Ubuntu Xfce arm64、OpenJDK 25)で `./tools/verify.sh` 全ゲートと実際の X11 ウィンドウを検証済みです。[Docker デスクトップ CI](#docker-デスクトップ-ci) を参照してください。ほかの OS や JDK バージョンは未検証です。

```sh
git clone https://github.com/YokoSpace/ImageJ-rs.git
cd ImageJ-rs
./tools/oracle/build_oracle.sh
cargo run --release -p ij-app
```

起動時に TIFF を開く場合:

```sh
cargo run --release -p ij-app -- /path/to/image.tif
```

アプリ内の **File → Open** から TIFF、PNG、JPEG、BMP、GIF を開けます。画像ファイルなしで試すなら、**File → New → Image... (8-bit Ramp)** で画像を作り、矩形を選択して **Analyze → Measure** を実行すると Results ウィンドウに計測結果が出ます。TIFF リーダーは対応する画像形式の PackBits、Deflate、LZW 圧縮も読み込めます。開発中のアプリなので、大切な画像はコピーを保存してから編集してください。

## 現在できること

- ツールバー、独立した画像ウィンドウ、ズーム、Results ウィンドウ、ImageJ に合わせたステータス表示と画像情報表示。
- 8-bit グレースケール・インデックスカラー、16-bit グレースケール、32-bit float、RGB の画像データ。データモデルと TIFF の読み書きでは複数スライスと C/Z/T 次元にも対応。
- ポイント、角度、折れ線、フリーハンド線、Text、Color Picker を含む全 14 種類のツールバー操作。ROI Manager では選択領域の登録、選択、削除、計測ができます。
- 表示範囲、Brightness & Contrast、ヒストグラムを伴うしきい値のライブ表示とマスク変換、二値画像の Erode／Dilate／Open／Close、計測、対応コマンドのマクロ記録。
- Edit → Cut、Copy、Paste、Clear、Fill、Draw。前景色・背景色、ROI マスク、Undo に対応します。
- File → New → Image、Edit → Clear Outside と Selection → Create Mask/Create Selection、Image → Transform の反転・回転、Image → Adjust → Size。自動しきい値選択は32-bit float画像とスタック全体のヒストグラムにも対応します。
- Crop、Duplicate、8-bit/16-bit/32-bit/RGB の画像型変換、Set Measurements、Set Scale、Analyze Particles、Histogram、Plot Profile、14 種類の Process → Math 演算、Image Calculator。対応するフィルタ、演算、二値変換はスタックにも適用できます。
- TIFF、PNG、JPEG の読み書きと Results 表の保存。対応する可逆形式の PNG と TIFF では画素を保持し、JPEG は非可逆圧縮で保存します。
- ハイパースタックの C/Z/T 操作、スライスのアニメーション再生、ImageJ に合わせた macOS のネイティブメニューバー（ほかの OS ではウィンドウ内メニュー）。
- 後述する**限定的な範囲**での従来の Java プラグイン実行と、Rust 製画像プラグイン用 API。
- 画像とスタックの相互変換、C/Z/T 軸の編集、チャンネルの分離・結合、Z Project、インデックスカラーのしきい値処理、Enhance Contrast、FFT と逆 FFT。
- 離れた領域や穴を含むマスクから複合 ROI（ShapeRoi）を作成して計測できます。Analyze → Calibrate で選べる濃度変換は Straight Line と Invert です。既存の校正を保持または解除することもできます。
- Subtract Background では Rolling Ball と Sliding Paraboloid を選択でき、プレビューとスタック処理に対応します。
- Find Maxima の出力は Single Points、Maxima Within Tolerance、Segmented Particles、Point Selection、List、Count の 6 種類です。
- BMP、GIF、連番画像の読み書きに対応します。GIF は全スライスを保存しますが、フレーム間隔やループ回数は保持しません。256 色を超える画像では Java と減色結果が異なる場合があります。
- Raw の読み込みには寸法とデータ形式の指定が必要です。ビット詰めの白黒画像、面順次 RGB、仮想スタックには未対応です。Raw 保存時にはヘッダーとスライス間の空き領域を除きます。Text Image は現在のスライスのみを保存し、UTF-8 の数値行列を読み込みます。Java の 16 進浮動小数点表記には未対応です。

**Macro Editor では信頼できる `.ijm` だけを実行してください。** 記録したマクロを編集し、Java で再実行できます。マクロの Results はアプリの計測表とは別に表示されます。マクロはファイルを変更でき、サンドボックスでは実行されません。

[コマンド台帳](docs/command_ledger.md) の RustTier1 は最初の検証対象、RustNative は追加で動作を確認したコマンドです。JavaBridge は Java 側の登録情報を示し、実行を保証しません。一部の TIFF 形式や専門的な処理には未対応です。Text は組み込みのビットマップフォントを使用します。

## ベンチマーク

1024×768・4スライスの8-bitノイズ画像をガウシアンぼかしで処理したところ、Rustは4.29 ms、ImageJ 1.54uは9.88 msでした。この条件ではRustが約2.3倍速く、全実行で画素のハッシュが一致しました。

![Java版とRust版のガウシアンぼかしの処理時間と最大メモリ使用量](docs/benchmarks/gaussian/gaussian-comparison.png)

Apple M4 Pro・macOS上で、RustのreleaseビルドとOpenJDK 27を使い、両版のスレッド数の上限を14として計測しました。8-bitスタックの値は5プロセスの中央値です。各プロセスでウォームアップ3回と計測10回を行っています。

最大RSSにはランタイムと一時バッファも含みます。Rustの並列処理は逐次処理よりメモリを使用します。ほかの画像での結果や元データ、再現コマンドは[計測ノート](docs/benchmarks/gaussian/README.md)にまとめています。

## 従来の ImageJ プラグイン

**Plugins → Installed Plugins** から従来の ImageJ プラグインディレクトリをスキャンし、項目を検査できます。スキャンと検査が完了したカタログはキャッシュされ、互換性のある項目は **Plugins** メニュー直下からワンクリックで実行できます。対応する通常の `PlugInFilter` は別の Java プロセスで実行し、8-bit、16-bit、32-bit、RGB 画像と通常のスタックを扱えます。`DOES_STACKS` を宣言するフィルタはスタック全体を処理できます。数値、文字列、選択肢、チェックボックスからなる標準的な `GenericDialog` 1 個は egui で表示できます。フィルタの対応範囲内で、インデックスカラー画像、ハイパースタック、画像内に収まる面積 ROI も渡せます。パレットやフィルタフラグには制限があり、複雑なダイアログには未対応です。

プラグイン実行にセキュリティ上のサンドボックスはありません。信頼できるコードだけを実行してください。[`ij-plugin-api` クレート](crates/ij-plugin-api/) には、画像と Results の変更を成功時だけ反映する型付きの Rust 製画像プラグイン API があります。

## 実装を検証する

```sh
./tools/verify.sh
```

このコマンドは Java の参照ソースの整合性を確認し、ImageJ 1.54u のオラクルをビルドし、Phase 3 の圧縮 TIFF → 粒子解析 → 保存を含む Java との差分テストと、従来の TIFF → ROI → 計測 → 保存の操作を実行します。成功時の最終行は `VERIFY_ALL_OK` です。検証結果は `verification/evidence/latest/` に保存されます。

### Docker デスクトップ CI

リポジトリには `Dockerfile` と `compose.yaml` も同梱しており、[Devin のコンテナ化チュートリアル](https://docs.devin.ai/ja/use-cases/tutorials/containerization)のパターンに沿って、Xfce デスクトップイメージ上にツールチェーン全体を構築します。デスクトップはコンテナ内で動作し、ブラウザから `https://localhost:3001/` でアクセスできます(自己署名証明書。ループバックのみなので公開しないでください)。ホスト側のポートは `DESKTOP_PORT` で変更できます。

```sh
./docker/ci check
```

このコマンドはイメージをビルドし、デスクトップのヘルスチェックを待ち、`./tools/verify.sh` を実行し、`ij-app` を実際の X11 ウィンドウとして開いて Ctrl+Q で終了し、検証結果を `desktop-evidence/` にコピーします。対話的に使うには `./docker/ci open` を実行し、ブラウザで `https://localhost:3001/` を開きます。テスト個別実行、GUI ウィンドウ操作(`windows`、`key`、`click`、`screenshot`)、ライブ編集用 compose オーバーレイは [Docker デスクトップ CI ランオブック](docs/docker-desktop-ci.md) を参照してください。`docker compose down` はコンテナ状態を破棄するため、関係ない環境で `./docker/ci down` を実行しないでください。

環境だけを簡単に確認する場合:

```sh
cargo run -p ij-cli -- doctor
```

`ij-cli` は検証用であり、ImageJ の汎用 CLI ではありません。現在のコマンドは `doctor`、`slice1`、`parity-check` です。

## リポジトリ構成

| パス | 役割 |
| --- | --- |
| [`crates/ij-core/`](crates/ij-core/) | I/O に依存しない画像・ROI・計測・処理ロジック |
| [`crates/ij-io/`](crates/ij-io/) | 画像形式と連番画像の読み書き |
| [`crates/ij-session/`](crates/ij-session/) | 画像、コマンド、計測結果、マクロ記録 |
| [`crates/ij-app/`](crates/ij-app/) | デスクトップアプリ |
| [`crates/ij-bridge/`](crates/ij-bridge/) | Java オラクルとプラグインのプロセス間連携 |
| [`crates/ij-plugin-api/`](crates/ij-plugin-api/) | 型付き Rust 製画像プラグインの API |
| [`original_imagej/`](original_imagej/) | 読み取り専用の ImageJ 参照ソース |
| [`tools/`](tools/) | オラクル、プラグインホスト、検証用スクリプト |

設計については [アーキテクチャの説明](docs/architecture_rationale.md) を参照してください。挙動を変更する場合は ImageJ 1.54u と比較し、`./tools/verify.sh` を実行してください。`original_imagej/` を編集しないなどの開発ルールは [AGENTS.md](AGENTS.md) にあります。

## 出典とライセンス

ImageJ は米国 NIH で開発されたパブリックドメインのプロジェクトです。詳しくは [`original_imagej/LICENSE.txt`](original_imagej/LICENSE.txt) を参照してください。Rust の各クレートは [`Cargo.toml`](Cargo.toml) で `MIT OR Apache-2.0` を宣言しています。

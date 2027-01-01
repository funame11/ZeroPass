<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128.png" alt="" width="96">
</p>

<h1 align="center">ZeroPass</h1>

<h3 align="center">サーバーもアカウントもいらない、パスワードとパスキーの管理アプリ。</h3>
<p align="center">金庫は自分の端末だけに置き、端末どうしが Wi-Fi や Bluetooth で直接同期します。</p>

<p align="center">
  <a href="#導入"><b>導入</b></a> · <a href="#できること">できること</a> ·
  <a href="#使い始める">使い始める</a> · <a href="#安全性">安全性</a> ·
  <a href="#ai-エージェント">AI エージェント</a> · <a href="#文書">文書</a>
</p>

<p align="center">
  <a href="https://github.com/funame11/ZeroPass/releases/latest"><img src="https://img.shields.io/github/v/release/funame11/ZeroPass?label=download&color=1d4ed8" alt="最新のリリース"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="GPL 3.0 ライセンス"></a>
  <a href="#必要なもの"><img src="https://img.shields.io/badge/platform-Windows%2011-8250df" alt="Windows 11"></a>
  <a href="docs/building.md"><img src="https://img.shields.io/badge/Rust-1.99%2B-d9703c" alt="Rust 1.99+"></a>
</p>

<p align="center"><sub><a href="README.md">English</a> · <b>日本語</b></sub></p>

<p align="center">
  <img src="docs/media/logins.png" alt="ZeroPass の画面。ログインの一覧と、パスワードを隠したまま開いたログイン" width="760">
</p>

> **ベータ版です。** 外部のセキュリティ監査をまだ受けておらず、リリースにはコード署名がありません。大切なアカウントには、ほかのログイン手段も残しておいてください。

## 導入

PowerShell で次を実行します。途中で 1 回、Windows が管理者の権限を求めます。

```powershell
irm https://github.com/funame11/ZeroPass/releases/latest/download/install-zeropass.ps1 | iex
```

終わったら、スタートメニューから **ZeroPass** を開いて、金庫を作ります。

ファイルから入れるときは、[最新のリリース](https://github.com/funame11/ZeroPass/releases/latest)からセットアップ（`ZeroPass-<版>-windows-x64-setup.exe`）を取ってきて実行します。発行元が不明という警告が出たら、**詳細情報**、**実行** の順に選びます。

[導入の詳しい説明](docs/user/ja/install.md) · [ダウンロードしたものを確かめる](#ダウンロードしたものを確かめる) · [ソースからビルドする（英語）](docs/building.md)

### 必要なもの

| | |
|---|---|
| **OS** | Windows 11（x64） |
| **ワンタイムコードとパスキー** | Windows Hello（PIN だけでも可） |
| **サイトへの入力** | Chrome、Edge、Firefox のどれか |
| **スマートフォン** | Android 版はまだ公開しておらず、[自分でビルド](apps/android/README.md)する必要があります |

macOS、Linux、iOS 向けの配布はありません。

## できること

| | |
|---|---|
| **ログインとノート** | マスターパスワードで開きます。Chrome、Edge、Firefox、Bitwarden、1Password から取り込めます |
| **ワンタイムコードとパスキー** | Windows Hello でだけ開きます。マスターパスワードを知られても、これらは開けません |
| **ブラウザ拡張** | ログインの入力、保存、更新をします。入力するのは、そのログインのサイトだけです |
| **同期** | 近くにある自分の端末どうしで直接行います。インターネットは通りません |
| **復旧** | 紙に書いた復旧鍵と、その鍵でだけ開く毎日のバックアップで元に戻せます |
| **AI エージェント** | サイトへのログインを頼めます。承認するのは利用者で、AI にパスワードは渡りません |

## 使い始める

アプリの画面は英語です。

1. **金庫を作ります。** 12 文字以上のマスターパスワードを決め、Windows Hello で確認します。
2. **復旧キットを作ります。** **Settings > Recovery kit** で出る鍵を紙に書き、続けてバックアップ先のフォルダを選びます。パスワードを忘れても、ほかの誰かが再設定することはできません。
3. **パスワードを取り込みます。** **Settings > Import** から行います。
4. **ブラウザ拡張を入れます。** ストアにはまだないので、インストール先から読み込みます。
   - **Chrome、Edge**: `chrome://extensions` か `edge://extensions` を開き、**デベロッパー モード**をオンにします。**パッケージ化されていない拡張機能を読み込む**（Edge では**展開して読み込み**）で、`C:\Program Files\ZeroPass\browser-extension\chrome` を選びます。
   - **Firefox**: [ユーザーガイド（英語）](docs/user/guide.md#the-browser-extension)を見てください。Firefox を閉じると、拡張は外れます。
5. **ほかの端末を加えます。** **Devices > Add a device** から行います。

それぞれの詳しい説明は、[ユーザーガイド（英語）](docs/user/guide.md)にあります。

## 安全性

- **サーバーもアカウントもありません。** 開発者の手元に利用者のデータはないので、そこから盗まれることもありません。
- **鍵をネットワークから離しています。** 鍵を持つプログラムは、ネットワークを使えないサンドボックスで動きます。ネットワークやブラウザとやり取りするプログラムは、金庫の鍵を持ちません。
- **インターネットを使うのは 1 つだけです。** 新しい版があるかを、多くても 20 時間に 1 回 GitHub に問い合わせます。**Settings > Updates** で止められます。

管理者の権限を持つマルウェアなど、防げないものもあります。[守り方と、守れないこと（英語）](docs/user/security.md)を読んでください。

脆弱性を見つけたときは、[非公開で報告](SECURITY.md)してください。

### ダウンロードしたものを確かめる

1 行の導入コマンドは、セットアップの SHA-256 を確かめます。[GitHub CLI](https://cli.github.com) にサインインしていれば、このリポジトリがビルドしたことも確かめます。リリースのファイルを自分で確かめるには、次を実行します。

```powershell
gh attestation verify <ファイル> --repo funame11/ZeroPass
```

ZeroPass が知らせる更新は、所有者が次の [minisign](https://jedisct1.github.io/minisign/) の鍵（鍵 ID `6986E5707040B376`）で、更新の情報（`update.json`）に署名したものだけです。

```
RWR2s0BwcOWGab2Q/MgJlrvdRTsyGVu5uQiMi5R9rv0ztLVsi63Rq2t+
```

ビルドは再現できるので、[同じファイルを自分で作って比べる（英語）](docs/building.md#compare-with-a-release)こともできます。

## AI エージェント

ZeroPass には MCP サーバー `zp-broker` が入っています。AI エージェントは、これを通して、金庫のログインでサイトにログインするよう頼めます。たとえば Claude Code には、次のように登録します。

```powershell
claude mcp add zeropass -- "C:\Program Files\ZeroPass\zp-broker.exe"
```

要求のたびに Windows Hello で承認すると、ZeroPass の拡張が自分でログインします。使う前に[注意点（英語）](docs/user/ai-agents.md)を読んでください。ページで JavaScript を実行できる AI や、通信の中身を読める AI には、入力した内容が見えるおそれがあります。

## 文書

| 使い方 | しくみ |
|---|---|
| [導入、更新、アンインストール](docs/user/ja/install.md) | [セキュリティの説明（英語）](docs/user/security.md) |
| [ユーザーガイド（英語）](docs/user/guide.md) | [ソースからのビルド（英語）](docs/building.md) |
| [バックアップと復旧（英語）](docs/user/recovery.md) | [設計文書](docs/README.md) |
| [困ったとき（英語）](docs/user/guide.md#when-something-does-not-work) | [変更点（英語）](docs/CHANGELOG.md) |

不具合や感想は [Issues](https://github.com/funame11/ZeroPass/issues) へお願いします。金庫のファイル、エクスポート、復旧鍵は、決して添付しないでください。

ZeroPass は [GNU General Public License バージョン 3](LICENSE) で配布する自由ソフトウェアです。いかなる保証もありません。

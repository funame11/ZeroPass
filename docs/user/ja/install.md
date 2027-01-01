<sub><a href="../install.md">English</a> · <b>日本語</b></sub>

# 導入、更新、アンインストール

| したいこと | 見るところ |
|---|---|
| ZeroPass を入れる | [導入](#導入) |
| ダウンロードしたものが本物か確かめる | [ダウンロードを確かめる](#ダウンロードを確かめる) |
| 新しい版にする | [更新](#更新) |
| ZeroPass を消す | [アンインストール](#アンインストール) |
| 自分でビルドする | [ソースからのビルド（英語）](../../building.md) |

## 必要なもの

- **Windows 11（x64）。** Windows 10 でも動くかもしれませんが、試していません。Linux と macOS 向けの配布はありません。
- **管理者の権限。** 入れるたびに 1 回使います。
- **Windows Hello。** ワンタイムコードとパスキーに使います。PIN だけでもかまいません（設定 > アカウント > サインイン オプション）。設定するまでは、ログインとノートだけを使えます。
- **Chrome、Edge、Firefox のどれか。** ブラウザ拡張に使います。
- **画面ロックを設定した Android 8.0 以降。** スマートフォンのアプリに使います。アプリはまだ公開していません（[The Android app（英語）](../guide.md#the-android-app)）。

## 導入

方法は 3 つあり、どれでも同じファイルが入ります。

### 1 行のコマンド

PowerShell（管理者でないもの）で次を実行します。

```powershell
irm https://github.com/funame11/ZeroPass/releases/latest/download/install-zeropass.ps1 | iex
```

最新のリリースのセットアップを取ってきて、リリースに書かれたファイルと同じか（SHA-256）を確かめます。[GitHub CLI](https://cli.github.com) にサインインしていれば、このリポジトリがビルドしたことも確かめます。そのあと、セットアップを実行します。

### セットアップ

[最新のリリース](https://github.com/funame11/ZeroPass/releases/latest)から `ZeroPass-<版>-windows-x64-setup.exe` を取ってきて実行します。終わると、ZeroPass を開くかを尋ねます。

ベータ版にはコード署名がないので、Windows が警告することがあります。SmartScreen が発行元不明と表示したら、**詳細情報**、**実行** の順に選びます。スマート アプリ コントロールがオンの PC では、実行できないことがあります。

### zip

`ZeroPass-<版>-windows-x64.zip` を取ってきて展開し、そのフォルダで次を実行します。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
```

### 入れたあと

スタートメニューから **ZeroPass** を開いて、金庫を作ります。続けて、[ブラウザ拡張を入れます](../../../README.ja.md#使い始める)。

セットアップが失敗したときは、理由を表示します。`--quiet` を付けたとき（1 行のコマンドはこれを使います）は、`C:\Program Files\ZeroPass Setup\setup.log` にも記録が残ります。

## インストーラーが変えるもの

- プログラムを `C:\Program Files\ZeroPass` に置きます。PC のすべての利用者が使えます。このフォルダを書き換えられるのは管理者だけで、ZeroPass はこの場所にあることで自分のプログラムを見分けます（[ADR-0008](../../adr/0008-windows-installation.md)）。
- スタートメニューと `PATH` に ZeroPass を加え、「インストールされているアプリ」にアンインストーラーを登録します。
- 金庫を持つ利用者がサインインすると、自動で起動するようにします。
- Windows ファイアウォールで、同じサブネットから同期デーモンへの接続を許します。

金庫はここにはありません。利用者ごとに `%LOCALAPPDATA%\ZeroPass\Vault` に置きます。

## ダウンロードを確かめる

実行する前に、GitHub CLI で確かめられます。

```powershell
gh attestation verify ZeroPass-<版>-windows-x64-setup.exe --repo funame11/ZeroPass
```

ファイルをビルドしたワークフローの実行とコミットを表示し、そこで作ったものでなければ失敗します。`Get-FileHash` の結果をリリースの `SHA256SUMS` と比べるだけでは、欠けずにダウンロードできたことしかわからず、出どころは確かめられません。

更新の情報を確かめるには、リリースから `update.json` と `update.json.minisig` を取ってきて、次を実行します。

```powershell
minisign -Vm update.json -P RWR2s0BwcOWGab2Q/MgJlrvdRTsyGVu5uQiMi5R9rv0ztLVsi63Rq2t+
```

[同じファイルを自分でビルドして比べる（英語）](../../building.md#compare-with-a-release)こともできます。

## 更新

ZeroPass は、開いたときに新しい版があるかを確かめます。多くても 20 時間に 1 回です。新しい版があれば、画面の隅に知らせが出ます。

- **Update**: 新しい版のセットアップを取ってきて、所有者が署名した更新の情報と同じファイルかを確かめてから実行します。Windows が管理者の権限を求めます。入れ替えのあいだ ZeroPass は閉じ、終わると新しい版を開くかを尋ねます。金庫はそのまま残り、施錠されます。
- **Not now**: 次に開くまで知らせを隠します。

**Settings > Updates** で、自動の確認を止めたり、すぐに確かめたりできます。確認では、最新のリリースの更新の情報を GitHub に求めます。GitHub に伝わるのは PC のアドレスと入っている版だけで、金庫のことは何も伝わりません。知らせるのは、所有者の署名がある、より新しい版だけです。オフラインなどで確認に失敗しても何も表示しません。理由は **Check now** で見られます。

ターミナルでは、`zp-update check`、`zp-update install`、`zp-update settings --automatic off` を使えます。

上のどの方法で新しい版を入れても、更新になります。金庫は残ります。動いている ZeroPass は先に終了し、施錠されます。

**Check now** が、更新を確かめる鍵がないビルドだと表示したときは、新しい版を知らせられません。[リリースのページ](https://github.com/funame11/ZeroPass/releases)を見てください（GitHub の **Watch > Custom > Releases** か、フィード `https://github.com/funame11/ZeroPass/releases.atom` でも受け取れます）。セキュリティの修正は、そこと、リポジトリのセキュリティアドバイザリーで知らせます。

## アンインストール

「インストールされているアプリ」で ZeroPass をアンインストールするか、次を実行します。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File "C:\Program Files\ZeroPass\uninstall.ps1"
```

金庫は `%LOCALAPPDATA%\ZeroPass\Vault` に残ります。金庫も消すときは、このフォルダを削除します。同じ金庫をほかの端末で使い続けるなら、先にその端末で、この PC を失効（**Devices > Revoke**）させてください。

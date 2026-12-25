# Backup and recovery

ZeroPass has no server, so nobody else holds a copy of your vault, and nobody can tell you a forgotten master password. If you lose every device of a vault, only what you kept yourself brings it back. Set this up on the day you create your vault.

## What to keep

1. **A second device** in the vault ([User guide](guide.md#more-devices)). This is the easiest backup: if one device is lost or locked out, another still has everything.
2. **A recovery kit**: a recovery key of 55 characters, written on paper.
3. **Backups**: files with the whole vault, which only the recovery key opens.
4. Optionally, **an encrypted export**: one file with every item, protected by a passphrase you choose (**Settings > Encrypted export**, or `zp-cli export <file>`). It opens with its passphrase alone, in any ZeroPass vault ([Restore from an encrypted export](#restore-from-an-encrypted-export)).

The recovery key and a backup work together: neither opens anything alone. Keep the paper and the backups in different places, and two of each if you can. There is no other way in: if every device is gone, and the paper or the last backup too, the vault is lost.

### Make a recovery kit

1. On any device of the vault, choose **Settings > Recovery kit > Make a recovery kit** (or run `zp-cli recovery-kit`). The device must have every part of the vault: Windows Hello, or the phone's screen lock or biometrics, confirms for your one-time codes and passkeys.
2. Write the recovery key down on paper. It is shown only once. Do not take a photo of it or save it in a file.
3. Choose **I have written it down** and enter the two groups ZeroPass asks for. This finds a slip of the pen while it can still be corrected.

A vault has one recovery kit, for all its devices. The other devices get it when they sync, without the recovery key. Settings shows when and on which device it was made: if it was not you, revoke that device and make a new kit.

Make a new kit if someone may have seen the paper, if you lost it, or if ZeroPass asks for it (the device that made the kit was revoked, or the kit does not cover part of the vault). The new key replaces the old one, but **backups made before still open with the old key only**: destroy the old paper and delete those backups once a new one is made.

### Choose a folder for backups

In **Settings > Backups**, choose **Choose a folder…** and pick a folder on another drive: a USB drive, or a disk you do not always carry with the computer. ZeroPass makes a backup at once. From then on, while the ZeroPass window is open, it makes one there once a day if something changed, also while the vault is locked. It keeps the last three that this computer made and never deletes any other file.

- If the drive is not plugged in, ZeroPass waits for it, and reminds you once the last backup is 30 days old. **Back up now** makes one at once.
- A backup does not need to be kept secret: without the recovery key it shows only its size and date. Whoever has the recovery key and a backup can open everything in it.
- ZeroPass never sends backups anywhere. If you choose a folder that another program copies to a cloud, that program does; we do not recommend it.
- On the command line, `zp-cli backup <file>` writes a backup.

### Check that it works

**Settings > Backups > Check my recovery kit…** (or `zp-cli check-backup <file>`) opens a backup with the key on your paper and counts what would come back. It changes nothing. Do this once after you set everything up, and again from time to time.

### On a phone

The same is under **Settings** in the phone app: make the recovery kit, choose a folder for backups, and check them. ZeroPass makes the daily backup there in the background, also while the vault is locked.

- **A folder on the phone itself is lost with the phone.** Choose one on a memory card or a USB drive, or copy the backup files to a computer from time to time. Android may also offer folders of cloud apps you have installed. A backup shows nothing without the recovery key, but it is that app, not ZeroPass, that sends it.
- One device that makes backups is enough: any backup holds what that device has, and what it synced from the others.

## When something goes wrong

### You forgot the master password of one device

- **With the recovery key**: on the unlock screen, choose **I forgot the master password**, and enter the recovery key and a new master password (or run `zp-cli reset-password`). You need no backup. Nothing else changes.
- **Without the recovery key, if another device of the vault still opens**: set this one up again from it. Each device has its own master password, so you choose a new one when it joins. ZeroPass syncs even while it is locked: leave this device near another one of the vault for a while first, so that its latest changes get there.
  - **Windows**: [put the vault file aside](#put-the-vault-file-aside). Open ZeroPass, choose **Join a vault from another device instead**, and give this device a new name. Once it has joined and synced, revoke the entry with the old name on another device (**Devices > Revoke**), and delete the file you put aside.
  - **Android**: if you can still unlock the app, choose **Settings > Delete the vault on this phone**; if not, clear the app's storage in Android's settings (Apps > ZeroPass > Storage). Then join again, and revoke the phone's old entry on another device.

### You lost a device, or it was stolen

On another device of the vault, open **Devices** and choose **Revoke** on its row. ZeroPass replaces the vault's keys, so the lost device gets nothing new. What it already held stays readable to whoever has the device and can unlock it: if it was stolen, change the passwords of the accounts that matter. Then set up a replacement by joining. If the revoked device had made the recovery kit, ZeroPass asks you to make a new one.

If it was your only device, [restore from a backup](#restore-from-a-backup).

### Windows Hello was reset, or your phone's screen lock was removed

Your one-time codes and passkeys are locked with a key that Windows Hello (on Android, the Keystore with the screen lock) keeps. That key can be lost: when Windows Hello is removed or set up anew, Windows is reinstalled, the TPM is cleared, or the phone's screen lock is removed. Then this device can no longer open its one-time codes and passkeys. Its logins and notes still open with the master password.

- **If another device has them**, set this device up again from it: as in [You forgot the master password of one device](#you-forgot-the-master-password-of-one-device) without the recovery key, after setting up Windows Hello (or a screen lock) again. **Get the keys** does not help here: it is for a device that never had these keys.
- **If no other device has them**: set up Windows Hello (or the screen lock) again, choose **Settings > Backups > Back up now** (making a backup does not need the lost key), check that the new backup opens with your recovery key, [put the vault file aside](#put-the-vault-file-aside) (on a phone: **Settings > Delete the vault on this phone**, once the backup is somewhere else too) and [restore from the backup](#restore-from-a-backup). It binds them to the new Windows Hello or screen lock.

### You lost every device, or the vault file is damaged

[Restore from a backup](#restore-from-a-backup), or [from an encrypted export](#restore-from-an-encrypted-export).

## Restore from a backup

If another device of the vault still opens, join from it instead: restoring removes every earlier device from the vault.

1. Install ZeroPass, on the same device or a new one: a backup of a computer opens on a phone too, and the other way round. Set up Windows Hello (on a phone: a screen lock) first, so that your one-time codes and passkeys come back too.
2. Open ZeroPass and choose **Restore from a backup**. (If it shows a vault instead, [put the vault file aside](#put-the-vault-file-aside) first.)
3. Choose the newest backup file (`.zpbackup`) and enter the recovery key: upper or lower case, with or without the dashes; `O` counts as `0`, `I` and `L` as `1`. ZeroPass shows when and on which device the backup was made and what it holds. Nothing has changed yet.
4. Choose a new master password and **Restore**.
5. In **Settings > Backups**, choose the folder for backups again.

On the command line: `zp-cli restore <file>`.

What restoring changes:

- This device becomes a new device of the vault. Every device the vault had before is revoked in it, and the vault's keys are replaced. If some of your other devices still exist, they no longer sync with it: before you set each of them up again, move anything it holds that the backup did not (an encrypted export from it, imported into the restored vault).
- The recovery key on your paper stays good. Use the same one from now on.
- Without Windows Hello or a screen lock, only your logins and notes can come back on this device. The backup still holds the rest: keep it, and restore from it where one of them is set up.

### Put the vault file aside

1. Close the ZeroPass window.
2. In a terminal, run `zp-cli daemon stop`. It locks everything and stops ZeroPass's background programs.
3. Rename `%LOCALAPPDATA%\ZeroPass\Vault\vault.zpvault` (to `vault-old.zpvault`, for example). Delete it only when you are sure that everything is back.

**Do not copy the vault file as a backup, and never put a copy back in its place just to go on using it.** A copy that is put back does not know what this device has changed since, and new changes then clash with those your other devices already hold: they refuse to sync with this device, and it has to be revoked and set up again. If a copy of the vault file is all you have, put it at that place and run `zp-cli recover` with the recovery key: it makes the copy a new device of the vault, as restoring does.

## If you made your recovery kit before backups existed

A recovery kit of an earlier version of ZeroPass opens only copies of the vault file of the computer where you made it. ZeroPass says so in Settings. Make a new kit: the old key stops working for this computer's vault file, so destroy the old paper. Copies of the vault file that you took earlier still open with the old key (`zp-cli recover`); delete them once you have a backup.

## Restore from an encrypted export

An encrypted export opens with its passphrase alone, in any vault:

1. Create a vault, or open the one to restore into.
2. **Settings > Import > Choose a file…**, pick the `.zpexport` file, enter its passphrase and choose **Import** (or `zp-cli import <file>`). Windows Hello may ask up to twice, for one-time codes and for passkeys.

An import adds new items: importing the same file twice gives two of each. An export cannot be revoked: it keeps revealing what the vault held when you made it, to whoever has the file and its passphrase. Delete old exports you no longer need.

If an import fails half way, nothing of the file is added, and you can try again.

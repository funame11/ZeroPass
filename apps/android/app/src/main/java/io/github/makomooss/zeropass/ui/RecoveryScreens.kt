package io.github.makomooss.zeropass.ui

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import io.github.makomooss.zeropass.BackupState
import java.text.DateFormat
import java.util.Date
import uniffi.zp_ffi.BackupContents
import uniffi.zp_ffi.Domain
import uniffi.zp_ffi.RecoveryInfo

/*
 * Getting the vault back (ADR-0017, docs/spec/android.md §7): the recovery
 * kit, the backups, starting anew from one, and a forgotten master password.
 */

private fun dateTime(ms: Long): String =
    DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(ms))

private fun words(domain: Domain): String = when (domain) {
    Domain.PASSWORD -> "logins and notes"
    Domain.TOTP -> "one-time codes"
    Domain.PASSKEY -> "passkeys"
}

/** What the user should do about recovery; `null` if nothing. */
fun recoveryAdvice(info: RecoveryInfo, backup: BackupState): String? {
    val kit = info.kit
    return when {
        kit == null && info.earlierKit ->
            "Your recovery kit is of an earlier version of ZeroPass and cannot open backups. Make a new one."
        kit == null ->
            "This vault has no recovery kit yet. Without one, a forgotten master password or a lost device can mean that the vault is lost."
        !kit.usable ->
            "The device that made the recovery kit (${kit.deviceName}) was removed from the vault, so the kit is not used any more. Make a new one."
        info.notCovered.isNotEmpty() ->
            "The recovery kit does not cover your ${info.notCovered.joinToString(" and ") { words(it) }}. Make a new one."
        backup.folder != null && backup.overdue ->
            if (backup.lastMs == 0L) {
                "No backup has been made in the folder you chose yet."
            } else {
                "The last backup is from ${dateTime(backup.lastMs)}. Make its folder reachable again, or choose another one."
            }
        else -> null
    }
}

/** A recovery key or a part of one, as the paper has it: shown, never suggested or learned. */
@Composable
private fun KeyField(value: String, onChange: (String) -> Unit, label: String, tag: String) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace),
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false),
        modifier = Modifier.fillMaxWidth().testTag(tag),
    )
}

/**
 * A recovery key just made, over everything else until it is written down: it
 * is shown this once, also if the vault locks meanwhile.
 */
@Composable
fun KitScreen(model: VaultModel, kit: NewKit) {
    val view = LocalView.current
    DisposableEffect(view) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
    BackHandler {
        model.ask("Leave without confirming? The recovery key is not shown again: without the paper you have to make a new kit.", "Leave") {
            model.discardKit()
        }
    }
    val asked = kit.asked
    Page {
        Text("Recovery key", style = MaterialTheme.typography.headlineSmall)
        if (asked == null) {
            Text(
                "Write this recovery key down on paper and keep it away from this phone and from your backups. It is shown only now. With it and a backup file you get the vault back if every device is lost; with it alone you can set a new master password here.",
            )
            Text(
                // Two groups to a line, to follow with the finger.
                kit.key.split("-").chunked(2).joinToString("\n") { it.joinToString("-") },
                style = MaterialTheme.typography.headlineSmall,
                fontFamily = FontFamily.Monospace,
                modifier = Modifier.testTag("recovery-key"),
            )
            Button(onClick = model::kitWrittenDown, modifier = Modifier.testTag("written-down")) { Text("I have written it down") }
        } else {
            var first by remember { mutableStateOf("") }
            var second by remember { mutableStateOf("") }
            Text("From your paper, enter these two groups of the recovery key:")
            KeyField(first, { first = it }, "Group ${asked.first + 1}", "group-first")
            KeyField(second, { second = it }, "Group ${asked.second + 1}", "group-second")
            Button(
                onClick = { model.confirmKit(first, second) },
                enabled = first.isNotBlank() && second.isNotBlank(),
                modifier = Modifier.testTag("confirm-kit"),
            ) { Text("Confirm") }
            TextButton(onClick = model::showKitAgain) { Text("Show the key again") }
        }
    }
}

/** The recovery kit and the backups, in the settings. */
@Composable
fun RecoverySection(model: VaultModel) {
    val recovery = model.state.recovery
    if (recovery == null) {
        Text("Recovery kit", style = MaterialTheme.typography.titleMedium)
        Text("Looking…")
        return
    }
    val (info, backup) = recovery
    val kit = info.kit
    val hasKit = kit != null || info.earlierKit
    val canBackUp = kit?.usable == true

    Text("Recovery kit", style = MaterialTheme.typography.titleMedium)
    if (kit != null) {
        val where = if (kit.thisDevice) "on this phone" else "on the device “${kit.deviceName}”"
        Text("This vault has a recovery kit, made on ${dateTime(kit.createdMs.toLong())} $where. It opens the backups of every device of the vault.")
        if (!kit.thisDevice) {
            Text("If nobody you trust made it there, revoke that device and make a new kit.", style = MaterialTheme.typography.bodySmall)
        }
    }
    recoveryAdvice(info, backup)?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("recovery-advice")) }
    OutlinedButton(
        onClick = {
            if (hasKit) {
                model.ask("Make a new recovery kit? It replaces the one before, on every device: backups made from now on open with the new key only.", "Make a new one") {
                    model.createKit(replace = true)
                }
            } else {
                model.createKit(replace = false)
            }
        },
        modifier = Modifier.testTag("make-kit"),
    ) { Text(if (hasKit) "Make a new recovery kit" else "Make a recovery kit") }

    Text("Backups", style = MaterialTheme.typography.titleMedium)
    Text(
        "A backup is one file with the whole vault, which only the recovery key opens. Choose a folder that is not lost with this phone, such as one on a memory card or a USB drive. ZeroPass makes a backup there about once a day if something changed, and keeps the last three it made.",
        style = MaterialTheme.typography.bodySmall,
    )
    val chooseFolder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { folder: Uri? ->
        if (folder != null) model.chooseBackupFolder(folder)
    }
    if (backup.folder != null) {
        val last = if (backup.lastMs == 0L) "none yet" else dateTime(backup.lastMs) + if (backup.upToDate) " (nothing changed since)" else ""
        Text("Folder: ${backup.folder}\nLast backup: $last", modifier = Modifier.testTag("backup"))
        if (!backup.there) Text("The folder cannot be reached now. ZeroPass goes on when it is back.")
        Button(onClick = model::backUp, enabled = canBackUp && backup.there, modifier = Modifier.testTag("back-up")) { Text("Back up now") }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = { chooseFolder.launch(null) }, enabled = canBackUp) { Text("Change the folder") }
            TextButton(onClick = {
                model.ask("Make no more backups? Those already made stay.", "Stop") { model.stopBackups() }
            }) { Text("Stop backups") }
        }
    } else {
        Button(onClick = { chooseFolder.launch(null) }, enabled = canBackUp, modifier = Modifier.testTag("choose-folder")) { Text("Choose a folder") }
        if (!canBackUp) Text("Make a recovery kit first: it is what opens a backup.", style = MaterialTheme.typography.bodySmall)
    }

    if (hasKit) {
        var checking by rememberSaveable { mutableStateOf(false) }
        if (checking) {
            Text("Opens a backup with the key on your paper and counts what would come back. Nothing is changed.")
            OpenBackup(model)
            val contents = model.state.chosen?.contents
            if (contents != null && contents.vaultId != model.state.status?.vaultId) {
                Text("This is a backup of another vault, not of this one.", color = MaterialTheme.colorScheme.error)
            }
            TextButton(onClick = {
                checking = false
                model.forgetBackup()
            }) { Text("Close") }
        } else {
            TextButton(onClick = { checking = true }, modifier = Modifier.testTag("check-kit")) { Text("Check my recovery kit") }
        }
    }
}

/**
 * Chooses a backup file, opens it with its recovery key and shows what it
 * holds: the first half of restoring, and all of checking.
 */
@Composable
private fun OpenBackup(model: VaultModel) {
    val chosen = model.state.chosen
    var key by remember { mutableStateOf("") }
    val chooseFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { file: Uri? ->
        if (file != null) model.chooseBackup(file)
    }
    // Any type: providers do not know what a .zpbackup is.
    OutlinedButton(onClick = { chooseFile.launch(arrayOf("*/*")) }, modifier = Modifier.testTag("choose-backup")) {
        Text(if (chosen == null) "Choose a backup file" else "Choose another file")
    }
    if (chosen == null) return
    Text(chosen.name, fontFamily = FontFamily.Monospace)
    val contents = chosen.contents
    if (contents == null) {
        KeyField(key, { key = it }, "Recovery key (from the paper)", "recovery-key-field")
        Button(
            onClick = { model.openBackup(key) },
            enabled = key.isNotBlank(),
            modifier = Modifier.testTag("open-backup"),
        ) { Text("Open the backup") }
    } else {
        Contents(contents)
    }
}

@Composable
private fun Contents(contents: BackupContents) {
    Column(Modifier.testTag("backup-contents")) {
        Text("The recovery key opens this backup. It was made on ${dateTime(contents.createdMs.toLong())} by the device “${contents.deviceName}” and holds:")
        for (entry in contents.domains) {
            val unreadable = if (entry.unreadable > 0u) ", ${entry.unreadable} more that this recovery kit cannot open" else ""
            val newer = if (entry.newer > 0u) ", ${entry.newer} more of a newer version of ZeroPass" else ""
            Text("• ${words(entry.domain).replaceFirstChar { it.uppercase() }}: ${entry.items}$unreadable$newer")
        }
    }
}

/** Starting the vault anew on this phone from a backup (docs/spec/backup.md §5). */
@Composable
fun RestoreScreen(model: VaultModel, onBack: () -> Unit) {
    var name by rememberSaveable { mutableStateOf(VaultModel.defaultName) }
    var password by remember { mutableStateOf("") }
    var repeated by remember { mutableStateOf("") }
    val back = {
        model.forgetBackup()
        onBack()
    }
    BackHandler(onBack = back)
    Page {
        Text("Restore from a backup", style = MaterialTheme.typography.headlineSmall)
        Text("You need a backup file (.zpbackup) and the recovery key you wrote down.")
        Text("If another device of the vault still opens, go back and join from it instead. Restoring removes every earlier device from the vault: they stop syncing.")
        OpenBackup(model)
        if (model.state.chosen?.contents != null) {
            PlainField(name, { name = it }, "Name of this phone", "name")
            SecretField(password, { password = it }, "New master password (12 characters or more)", "password")
            SecretField(repeated, { repeated = it }, "New master password again", "password-again")
            Button(
                onClick = { model.restore(password, repeated, name) },
                enabled = password.length >= 12 && name.isNotBlank(),
                modifier = Modifier.testTag("restore"),
            ) { Text("Restore") }
        }
        TextButton(onClick = back) { Text("Back") }
    }
}

/** A new master password with the recovery key (docs/spec/backup.md §6). */
@Composable
fun ResetPasswordScreen(model: VaultModel, onBack: () -> Unit) {
    var key by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var repeated by remember { mutableStateOf("") }
    BackHandler(onBack = onBack)
    Page {
        Text("Set a new master password", style = MaterialTheme.typography.headlineSmall)
        Text("With the recovery key you wrote down. Nothing else changes: this phone stays in the vault, and the recovery key stays good.")
        KeyField(key, { key = it }, "Recovery key (from the paper)", "recovery-key-field")
        SecretField(password, { password = it }, "New master password (12 characters or more)", "password")
        SecretField(repeated, { repeated = it }, "New master password again", "password-again")
        Button(
            onClick = { model.resetMasterPassword(key, password, repeated) },
            enabled = key.isNotBlank() && password.length >= 12,
            modifier = Modifier.testTag("reset-password"),
        ) { Text("Set the password") }
        TextButton(onClick = onBack) { Text("Back") }
    }
}

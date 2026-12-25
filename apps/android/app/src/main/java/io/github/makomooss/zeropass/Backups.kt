package io.github.makomooss.zeropass

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.util.Log
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.io.FileOutputStream
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.TimeUnit
import uniffi.zp_ffi.VaultClient

/** How the backups of this phone stand. */
data class BackupState(
    /** The name of the folder the user chose; `null` if none. */
    val folder: String? = null,
    /** Whether the folder can be reached now. */
    val there: Boolean = false,
    /** When the last one was written (milliseconds since 1970); 0 if never. */
    val lastMs: Long = 0,
    /** Whether the last one holds everything the vault holds now. */
    val upToDate: Boolean = false,
    /** Whether the last good one is more than 30 days old. */
    val overdue: Boolean = false,
)

/**
 * The folder backups go to (docs/spec/backup.md §4, docs/spec/android.md §7).
 * The user chooses it in the system's picker; this app can reach that folder
 * and nothing else outside its own. What is written there is sealed to the
 * recovery key by the vault process.
 */
object Backups {
    private const val PREFERENCES = "backups"
    private const val MIME = "application/octet-stream"

    /** How many backups of this phone are kept in the folder. */
    private const val KEEP = 3
    private val EVERY = TimeUnit.DAYS.toMillis(1)
    private val OVERDUE = TimeUnit.DAYS.toMillis(30)

    private fun preferences(context: Context) =
        context.applicationContext.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)

    private fun folder(context: Context): Uri? =
        preferences(context).getString("folder", null)?.let(Uri::parse)

    /** The documents this phone wrote to the folder, the newest last. */
    private fun files(context: Context): List<Uri> =
        (preferences(context).getString("files", "") ?: "").lines().filter { it.isNotEmpty() }.map(Uri::parse)

    /** The folder itself, as a document. */
    private fun root(folder: Uri): Uri =
        DocumentsContract.buildDocumentUriUsingTree(folder, DocumentsContract.getTreeDocumentId(folder))

    /** The name of a document; `null` if it cannot be reached. */
    fun nameOf(context: Context, document: Uri): String? = try {
        context.contentResolver
            .query(document, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
    } catch (_: Exception) {
        // Removed, unplugged, or the permission is gone.
        null
    }

    /** Sends backups to [folder] from now on, or makes none (`null`). Those already made stay. */
    @Synchronized
    fun choose(context: Context, folder: Uri?) {
        val before = folder(context)
        if (before == folder) return
        val access = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        if (folder != null) context.contentResolver.takePersistableUriPermission(folder, access)
        val name = folder?.let { nameOf(context, root(it)) }
        preferences(context).edit().clear().apply {
            if (folder != null) putString("folder", folder.toString()).putString("name", name ?: "")
        }.commit()
        if (before != null) {
            try {
                context.contentResolver.releasePersistableUriPermission(before, access)
            } catch (_: SecurityException) {
                // It was gone already.
            }
        }
        BackupWorker.schedule(context)
    }

    fun chosen(context: Context): Boolean = folder(context) != null

    /** How things stand; [state] names what a backup made now would hold. */
    @Synchronized
    fun state(context: Context, vaultId: String, state: String): BackupState {
        val folder = folder(context) ?: return BackupState()
        val known = preferences(context)
        val name = nameOf(context, root(folder))
        val current = known.getLong("current", 0)
        return BackupState(
            folder = name ?: known.getString("name", null)?.ifEmpty { null } ?: "the folder you chose",
            there = name != null,
            lastMs = known.getLong("written", 0),
            upToDate = upToDate(context, vaultId, state),
            overdue = System.currentTimeMillis() - current >= OVERDUE,
        )
    }

    private fun upToDate(context: Context, vaultId: String, state: String): Boolean {
        val known = preferences(context)
        return state.isNotEmpty() && known.getString("vault", "") == vaultId && known.getString("state", "") == state &&
            files(context).lastOrNull()?.let { nameOf(context, it) } != null
    }

    /** Makes a backup now. The vault may be locked. Returns how many changes are not in it. */
    @Synchronized
    fun write(context: Context, client: VaultClient): UInt {
        val folder = folder(context) ?: throw IOException("choose a folder for the backups first")
        val resolver = context.contentResolver
        if (nameOf(context, root(folder)) == null) throw IOException("the backup folder cannot be reached")
        val vaultId = client.status().vaultId
        val backup = client.makeBackup()
        val known = preferences(context)

        // What an attempt that was cut short left behind.
        known.getString("unfinished", null)?.let { remove(resolver, Uri.parse(it)) }

        val now = System.currentTimeMillis()
        val time = SimpleDateFormat("yyyy-MM-dd-HHmm", Locale.ROOT).apply { timeZone = TimeZone.getTimeZone("UTC") }
        // The provider gives another name if this one is taken: no file is replaced.
        val document = DocumentsContract.createDocument(resolver, root(folder), MIME, "zeropass-${time.format(Date(now))}.zpbackup")
            ?: throw IOException("the backup folder does not take files")
        known.edit().putString("unfinished", document.toString()).commit()
        try {
            val descriptor = resolver.openFileDescriptor(document, "w") ?: throw IOException("the backup file cannot be opened")
            descriptor.use {
                FileOutputStream(it.fileDescriptor).use { out ->
                    out.write(backup.file)
                    out.flush()
                    try {
                        it.fileDescriptor.sync()
                    } catch (_: IOException) {
                        // Not every provider hands out a real file.
                    }
                }
            }
        } catch (error: Exception) {
            remove(resolver, document)
            known.edit().remove("unfinished").commit()
            throw error
        }

        // Backups of a vault that was here before are not ours to remove.
        val files = (if (known.getString("vault", "") == vaultId) files(context) else emptyList()) + document
        known.edit()
            .remove("unfinished")
            .putString("vault", vaultId)
            .putString("state", backup.state)
            .putString("files", files.takeLast(KEEP).joinToString("\n"))
            .putLong("written", now)
            .putLong("current", now)
            .commit()
        files.dropLast(KEEP).forEach { remove(resolver, it) }
        return backup.leftOut
    }

    private fun remove(resolver: ContentResolver, document: Uri) {
        try {
            DocumentsContract.deleteDocument(resolver, document)
        } catch (_: Exception) {
            // Gone already, or out of reach: it is no longer looked after.
        }
    }

    /**
     * Makes a backup if a day has passed and something changed since the last.
     * A folder that cannot be reached is no failure: its card or drive may be
     * out, and the screen tells how old the last backup is.
     */
    @Synchronized
    fun writeIfDue(context: Context, client: VaultClient) {
        val folder = folder(context) ?: return
        val known = preferences(context)
        val now = System.currentTimeMillis()
        // Also if the clock was set back.
        if (now - known.getLong("current", 0) in 0 until EVERY) return
        if (nameOf(context, root(folder)) == null) return
        val state = client.recoveryStatus().backupState
        // No recovery kit, or one that is not used any more: the screen says so.
        if (state.isEmpty()) return
        if (upToDate(context, client.status().vaultId, state)) {
            known.edit().putLong("current", now).commit()
        } else {
            write(context, client)
        }
    }

    /** The largest backup this app reads: it is held in memory. */
    private const val MAX_BYTES = 64 * 1024 * 1024

    /** Reads a file the user chose. */
    fun read(context: Context, document: Uri): ByteArray {
        val input = context.contentResolver.openInputStream(document) ?: throw IOException("the file cannot be opened")
        input.use {
            val out = java.io.ByteArrayOutputStream()
            val part = ByteArray(64 * 1024)
            while (true) {
                val count = it.read(part)
                if (count < 0) return out.toByteArray()
                if (out.size() + count > MAX_BYTES) throw IOException("the file is too large for this phone: restore it on a computer")
                out.write(part, 0, count)
            }
        }
    }
}

/**
 * Looks every few hours whether the daily backup is due. Needs no key: the
 * vault process seals the backup to the recovery kit.
 */
class BackupWorker(context: Context, parameters: WorkerParameters) : Worker(context, parameters) {
    override fun doWork(): Result {
        val context = applicationContext
        if (!Vault.file(context).exists()) return Result.success()
        try {
            Vault.inBackground(context) { Backups.writeIfDue(context, it) }
        } catch (error: Exception) {
            // The next look tries again; the screen tells how old the last one is.
            Log.w(TAG, "no backup was made", error)
        }
        return Result.success()
    }

    companion object {
        private const val TAG = "ZeroPass"
        private const val WORK = "backup"

        /** Starts or stops the daily backup, as the settings say. */
        fun schedule(context: Context) {
            val work = WorkManager.getInstance(context)
            if (!Backups.chosen(context) || !Vault.file(context).exists()) {
                work.cancelUniqueWork(WORK)
                return
            }
            val request = PeriodicWorkRequestBuilder<BackupWorker>(6, TimeUnit.HOURS)
                .setConstraints(Constraints.Builder().setRequiresBatteryNotLow(true).build())
                .build()
            work.enqueueUniquePeriodicWork(WORK, ExistingPeriodicWorkPolicy.KEEP, request)
        }
    }
}

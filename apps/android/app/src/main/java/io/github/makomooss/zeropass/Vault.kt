package io.github.makomooss.zeropass

import android.content.Context
import java.io.File
import uniffi.zp_ffi.VaultClient

/**
 * The vault, as the app process holds it: a client of the vault process, which
 * stores the vault file in [file] for it. Open it off the main thread.
 */
object Vault {
    private var binding: VaultBinding? = null
    private var client: VaultClient? = null

    fun file(context: Context) = File(context.filesDir, "vault.zpvault")

    /**
     * The client, connecting to the vault process on first use, and again
     * after that process died: the new one knows no vault until it is given
     * the file and the key store anew. Do not keep the client; ask each time.
     */
    @Synchronized
    fun client(context: Context): VaultClient {
        client?.let { if (binding?.lost == false) return it }
        // What is left of a process that died, or of an attempt that failed.
        close()
        val app = context.applicationContext
        val binding = VaultBinding(app).also { binding = it }
        return VaultClient.open(binding, file(app).path, KeystoreKeyStore(app)).also { client = it }
    }

    /** One at a time: each ends by letting the vault process go. */
    private val background = Any()

    /**
     * Runs [work] with the vault while nobody may be looking; afterwards the
     * vault process goes, keys and all, unless the app is on screen.
     */
    fun <T> inBackground(context: Context, work: (VaultClient) -> T): T = synchronized(background) {
        try {
            work(client(context))
        } finally {
            if (Prompts.foreground == null) close()
        }
    }

    /** Closes the vault: the vault process wipes its keys and ends. */
    @Synchronized
    fun close() {
        client?.close()
        client = null
        binding?.unbind()
        binding = null
    }
}

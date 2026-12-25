package io.github.makomooss.zeropass.ui

import java.security.SecureRandom

/** What the screens do with a recovery key: ask whether it was written down right. */
object RecoveryKey {
    /** Two different groups of [key] to ask for. */
    fun pickGroups(key: String): Pair<Int, Int> {
        val count = key.trim().split("-").size
        val random = SecureRandom()
        val first = random.nextInt(count)
        val second = (first + 1 + random.nextInt(count - 1)) % count
        return if (first < second) first to second else second to first
    }

    /** As a recovery key is read: any case, O for 0, I and L for 1. */
    private fun normal(text: String): String =
        text.uppercase().filterNot { it.isWhitespace() || it == '-' }.replace('O', '0').replace('I', '1').replace('L', '1')

    /** Whether [typed] are the groups [asked] for of [key]. */
    fun matches(key: String, asked: Pair<Int, Int>, typed: Pair<String, String>): Boolean {
        val groups = key.trim().split("-").map(::normal)
        return groups[asked.first] == normal(typed.first) && groups[asked.second] == normal(typed.second)
    }
}

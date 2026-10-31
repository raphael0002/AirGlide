package app.airmouse

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import app.airmouse.core.generateIdentity
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The phone's long-term Noise private key, encrypted at rest with an AES-256-GCM key that never
 * leaves the Android Keystore (hardware-backed where the device supports it). Only the
 * ciphertext is stored in app-private preferences, which are excluded from backups.
 *
 * Keystore cannot run X25519 for Noise itself, so the key is unwrapped into memory for the
 * lifetime of the link; that is the standard way to keep a protocol key under Keystore protection.
 */
class IdentityStore(
    context: Context,
    prefsName: String = "identity",
    private val keyAlias: String = "airmouse_identity"
) {
    private val prefs = context.getSharedPreferences(prefsName, Context.MODE_PRIVATE)

    /** The stored private key, or a new one (stored first) if there is none or it is unreadable. */
    fun load(): ByteArray {
        val iv = prefs.getString(KEY_IV, null)
        val sealed = prefs.getString(KEY_SEALED, null)
        if (iv != null && sealed != null) {
            runCatching { decrypt(Base64.decode(iv, Base64.NO_WRAP), Base64.decode(sealed, Base64.NO_WRAP)) }
                .getOrNull()
                ?.let { return it }
        }
        // First run, or the Keystore key is gone (e.g. data restored to a new device):
        // a new identity means pairing again, which is the safe outcome.
        val fresh = generateIdentity()
        val cipher = Cipher.getInstance(TRANSFORMATION).apply { init(Cipher.ENCRYPT_MODE, secretKey()) }
        val encrypted = cipher.doFinal(fresh)
        prefs.edit {
            putString(KEY_IV, Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
            putString(KEY_SEALED, Base64.encodeToString(encrypted, Base64.NO_WRAP))
        }
        return fresh
    }

    /** Deletes the stored identity and its Keystore key. */
    fun clear() {
        prefs.edit { clear() }
        KeyStore.getInstance(KEYSTORE).apply { load(null) }.deleteEntry(keyAlias)
    }

    private fun decrypt(iv: ByteArray, sealed: ByteArray): ByteArray {
        val keyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        val key = keyStore.getKey(keyAlias, null) as? SecretKey ?: error("no key")
        return Cipher
            .getInstance(TRANSFORMATION)
            .apply { init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, iv)) }
            .doFinal(sealed)
    }

    private fun secretKey(): SecretKey {
        val keyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (keyStore.getKey(keyAlias, null) as? SecretKey)?.let { return it }
        val spec =
            KeyGenParameterSpec
                .Builder(keyAlias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(KEY_BITS)
                .build()
        return KeyGenerator
            .getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
            .apply { init(spec) }
            .generateKey()
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
        const val KEY_BITS = 256
        const val KEY_IV = "iv"
        const val KEY_SEALED = "sealed_private_key"
    }
}

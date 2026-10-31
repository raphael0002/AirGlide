package app.airmouse

import android.app.Activity
import android.content.Context
import android.content.SharedPreferences
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import android.util.Base64
import androidx.core.content.edit
import app.airmouse.core.UnlockStatus
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** What the Remote Unlock card and dialogs show. */
data class RemoteUnlockUi(
    /** This phone holds a share for the connected computer. */
    val enrolled: Boolean = false,
    /** A request or approval is on its way. */
    val busy: Boolean = false,
    /** The computer's last answer. */
    val status: UnlockStatus? = null,
    /** The connected computer is handing over a share: ask the user to set Remote Unlock up. */
    val offer: Boolean = false
)

/** The words for a computer's answer. */
fun unlockMessage(status: UnlockStatus): Int = when (status) {
    UnlockStatus.UNLOCKED -> R.string.unlock_done
    UnlockStatus.DISABLED -> R.string.unlock_disabled
    UnlockStatus.STALE -> R.string.unlock_stale
    UnlockStatus.WRONG_SHARE -> R.string.unlock_wrong_share
    UnlockStatus.UNAVAILABLE -> R.string.unlock_unavailable
    UnlockStatus.PASSWORD_REJECTED -> R.string.unlock_password_rejected
}

/**
 * The phone's half of the Remote Unlock key, one per computer. It is
 * stored encrypted under an AES key in Android Keystore (StrongBox where the phone has it) that
 * needs a strong biometric for every single use and is destroyed when a new fingerprint or face
 * is enrolled. Only that ciphertext is kept, in app-private preferences excluded from backups.
 */
class UnlockVault(context: Context, private val prefs: SharedPreferences = context.prefs()) {
    /** Whether this phone holds a share for the computer with [fingerprint]. */
    fun has(fingerprint: String): Boolean = prefs.contains(sealedKey(fingerprint))

    /**
     * A fresh key for [fingerprint] (any old one is deleted) and a cipher ready to seal a share
     * with it once the user approves with a biometric.
     */
    fun sealingCipher(fingerprint: String): Cipher {
        forget(fingerprint)
        val key = newKey(alias(fingerprint))
        return Cipher.getInstance(TRANSFORMATION).apply { init(Cipher.ENCRYPT_MODE, key) }
    }

    /** Seals [share] with an authenticated [cipher] from [sealingCipher], then wipes [share]. */
    fun seal(fingerprint: String, cipher: Cipher, share: ByteArray) {
        try {
            val sealed = cipher.doFinal(share)
            // Written to disk before returning: the computer goes live as soon as we confirm.
            prefs.edit(commit = true) {
                putString(ivKey(fingerprint), Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
                putString(sealedKey(fingerprint), Base64.encodeToString(sealed, Base64.NO_WRAP))
            }
        } finally {
            share.fill(0)
        }
    }

    /**
     * A cipher ready to open the share once the user approves with a biometric, or null when
     * there is none or a new biometric was enrolled since (then the share is forgotten).
     */
    fun openingCipher(fingerprint: String): Cipher? {
        val iv = prefs.getString(ivKey(fingerprint), null) ?: return null
        val key = keyStore().getKey(alias(fingerprint), null) as? SecretKey ?: return null
        return try {
            Cipher.getInstance(TRANSFORMATION).apply {
                init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(TAG_BITS, Base64.decode(iv, Base64.NO_WRAP)))
            }
        } catch (_: KeyPermanentlyInvalidatedException) {
            forget(fingerprint)
            null
        }
    }

    /** The share, decrypted with an authenticated [cipher] from [openingCipher]. Wipe it after use. */
    fun open(fingerprint: String, cipher: Cipher): ByteArray? {
        val sealed = prefs.getString(sealedKey(fingerprint), null) ?: return null
        return cipher.doFinal(Base64.decode(sealed, Base64.NO_WRAP))
    }

    /** Deletes the share and its key. */
    fun forget(fingerprint: String) {
        prefs.edit {
            remove(ivKey(fingerprint))
            remove(sealedKey(fingerprint))
        }
        runCatching { keyStore().deleteEntry(alias(fingerprint)) }
    }

    private fun newKey(alias: String): SecretKey {
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        return try {
            generator.init(spec(alias, strongBox = true))
            generator.generateKey()
        } catch (_: StrongBoxUnavailableException) {
            generator.init(spec(alias, strongBox = false))
            generator.generateKey()
        }
    }

    private fun spec(alias: String, strongBox: Boolean) = KeyGenParameterSpec
        .Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(KEY_BITS)
        .setUserAuthenticationRequired(true)
        .setInvalidatedByBiometricEnrollment(true)
        .setIsStrongBoxBacked(strongBox)
        .apply {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                // Every single use needs a fresh strong biometric; no PIN fallback.
                setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
            } else {
                // -1 means per operation, biometric only: the API 28-29 way to say the same.
                @Suppress("DEPRECATION")
                setUserAuthenticationValidityDurationSeconds(-1)
            }
        }.build()

    private fun keyStore() = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    private fun alias(fingerprint: String) = "airglide_unlock_$fingerprint"

    private fun ivKey(fingerprint: String) = "iv_$fingerprint"

    private fun sealedKey(fingerprint: String) = "share_$fingerprint"

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
        const val KEY_BITS = 256
    }
}

private fun Context.prefs(): SharedPreferences = getSharedPreferences("unlock", Context.MODE_PRIVATE)

/**
 * Whether the phone has a strong biometric enrolled (Remote Unlock needs one). Android 9 has no
 * way to ask; there the prompt itself reports a missing biometric.
 */
fun hasStrongBiometric(context: Context): Boolean {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return true
    val manager = context.getSystemService(BiometricManager::class.java) ?: return false
    return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        val strong = BiometricManager.Authenticators.BIOMETRIC_STRONG
        manager.canAuthenticate(strong) == BiometricManager.BIOMETRIC_SUCCESS
    } else {
        @Suppress("DEPRECATION")
        manager.canAuthenticate() == BiometricManager.BIOMETRIC_SUCCESS
    }
}

/**
 * Asks for a strong biometric that unlocks [cipher] (the system prompt, never a PIN), then calls
 * [onApproved] with the authenticated cipher, or [onCancelled].
 */
fun askBiometric(
    activity: Activity,
    title: String,
    subtitle: String,
    cipher: Cipher,
    onApproved: (Cipher) -> Unit,
    onCancelled: () -> Unit
) {
    val executor = activity.mainExecutor
    val prompt = BiometricPrompt
        .Builder(activity)
        .setTitle(title)
        .setSubtitle(subtitle)
        .setNegativeButton(activity.getString(R.string.cancel), executor) { _, _ -> onCancelled() }
        .apply {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) setConfirmationRequired(true)
        }.build()
    prompt.authenticate(
        BiometricPrompt.CryptoObject(cipher),
        CancellationSignal(),
        executor,
        object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                result.cryptoObject?.cipher?.let(onApproved) ?: onCancelled()
            }

            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) = onCancelled()
        }
    )
}

package com.zibblu.android

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.annotation.Keep
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@Keep
object ZibbluCredentials {
    private const val alias = "zibblu-credentials-v1"
    private const val ivSize = 12

    @JvmStatic
    @Synchronized
    fun access(context: Context, action: String, account: String, input: ByteArray?): ByteArray? {
        val store = context.getSharedPreferences("protected_credentials", Context.MODE_PRIVATE)
        if (action == "delete") {
            check(store.edit().remove(account).commit())
            return null
        }
        val value = if (action == "read") store.getString(account, null) ?: return null else null
        val keys = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        if (action == "read") {
            val key = keys.getKey(alias, null) as SecretKey
            val sealed = Base64.decode(value, Base64.NO_WRAP)
            require(sealed.size >= ivSize + 16)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, sealed, 0, ivSize))
            cipher.updateAAD(account.toByteArray())
            return cipher.doFinal(sealed, ivSize, sealed.size - ivSize)
        }
        require(action == "write" && input != null)
        try {
            val key = keys.getKey(alias, null) as? SecretKey ?: KeyGenerator
                .getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
                    init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).setKeySize(256).build())
                }.generateKey()
            cipher.init(Cipher.ENCRYPT_MODE, key)
            cipher.updateAAD(account.toByteArray())
            check(cipher.iv.size == ivSize)
            val encoded = Base64.encodeToString(cipher.iv + cipher.doFinal(input), Base64.NO_WRAP)
            check(store.edit().putString(account, encoded).commit())
            return null
        } finally {
            input.fill(0)
        }
    }
}

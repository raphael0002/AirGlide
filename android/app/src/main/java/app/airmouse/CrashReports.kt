package app.airmouse

import android.content.Context
import io.sentry.Sentry
import io.sentry.SentryOptions
import io.sentry.android.core.SentryAndroid

/**
 * Opt-in crash reporting (Sentry, no personal data). Off unless the user turns it on in
 * Settings, and absent from builds without a Sentry project (`airmouse.sentryDsn`). Reports carry
 * the crash's stack trace and the phone model and Android version only: no user, no installation
 * ID, no breadcrumbs (so no taps, screens or network events), no screenshots, never input.
 */
object CrashReports {
    /** This build can send crash reports. */
    val available: Boolean get() = BuildConfig.SENTRY_DSN.isNotBlank()

    fun apply(context: Context, enabled: Boolean) {
        if (!available) return
        if (!enabled) {
            Sentry.close()
            return
        }
        SentryAndroid.init(context.applicationContext) { options ->
            options.dsn = BuildConfig.SENTRY_DSN
            options.isSendDefaultPii = false
            options.maxBreadcrumbs = 0
            options.beforeBreadcrumb = SentryOptions.BeforeBreadcrumbCallback { _, _ -> null }
            options.isAttachScreenshot = false
            options.isAttachViewHierarchy = false
            options.isEnableAutoSessionTracking = false
            options.isEnableUserInteractionBreadcrumbs = false
            options.isEnableUserInteractionTracing = false
            options.beforeSend =
                SentryOptions.BeforeSendCallback { event, _ ->
                    event.apply {
                        user = null
                        serverName = null
                        request = null
                        breadcrumbs = null
                    }
                }
        }
    }
}

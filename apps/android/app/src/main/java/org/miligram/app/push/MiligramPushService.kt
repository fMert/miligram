package org.miligram.app.push

import android.app.Activity
import android.content.Context
import org.miligram.app.MiligramSession
import org.miligram.app.NotificationMode
import org.miligram.app.PushEndpointInfo
import org.miligram.app.sync.MiligramSyncService
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/**
 * Primary FOSS push receiver using UnifiedPush (zero Google Play Services / FCM).
 * Registers WebPush endpoint + P-256 keys (`p256dh`, `auth`) with `miligram-core`.
 */
class MiligramPushService : PushService() {

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        MiligramSession.init(applicationContext)
        val keys = endpoint.pubKeySet
        MiligramSession.onUnifiedPushEndpoint(
            PushEndpointInfo(
                url = endpoint.url,
                p256dh = keys?.pubKey.orEmpty(),
                auth = keys?.auth.orEmpty(),
            ),
        )
        // UnifiedPush is active; stop the foreground-service fallback if running.
        MiligramSyncService.stop(applicationContext)
    }

    override fun onMessage(message: PushMessage, instance: String) {
        MiligramSession.init(applicationContext)
        val preview = if (message.decrypted) {
            message.content.decodeToString().take(180).ifBlank { "New Telegram message" }
        } else {
            "New encrypted Telegram notification"
        }
        MiligramSession.postMessageNotification(applicationContext, "Miligram", preview)
        MiligramSession.requestSyncRefresh()
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        MiligramSession.init(applicationContext)
        MiligramSession.updateNotificationMode(
            NotificationMode.FOREGROUND_SYNC,
            "UnifiedPush failed ($reason); using fallback sync",
        )
        MiligramSyncService.start(applicationContext)
    }

    override fun onUnregistered(instance: String) {
        MiligramSession.init(applicationContext)
        MiligramSession.updateNotificationMode(
            NotificationMode.FOREGROUND_SYNC,
            "UnifiedPush unregistered; using fallback sync",
        )
        MiligramSyncService.start(applicationContext)
    }

    override fun onTempUnavailable(instance: String) {
        MiligramSession.updateNotificationMode(
            NotificationMode.UNIFIED_PUSH,
            "UnifiedPush temporarily unavailable",
        )
    }

    companion object {
        fun hasDistributor(context: Context): Boolean =
            UnifiedPush.getDistributors(context).isNotEmpty()

        /**
         * Selects UnifiedPush when any distributor is installed; otherwise automatically
         * starts [MiligramSyncService] as the FOSS fallback notification transport.
         */
        fun configureNotifications(activity: Activity) {
            val distributors = UnifiedPush.getDistributors(activity)
            if (distributors.isEmpty()) {
                MiligramSession.updateNotificationMode(
                    NotificationMode.FOREGROUND_SYNC,
                    "No UnifiedPush distributor; fallback sync active",
                )
                MiligramSyncService.start(activity)
                return
            }

            UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { success ->
                if (success) {
                    MiligramSession.updateNotificationMode(
                        NotificationMode.UNIFIED_PUSH,
                        "Registering with UnifiedPush...",
                    )
                    UnifiedPush.register(activity)
                } else {
                    MiligramSession.updateNotificationMode(
                        NotificationMode.FOREGROUND_SYNC,
                        "No distributor selected; fallback sync active",
                    )
                    MiligramSyncService.start(activity)
                }
            }
        }
    }
}

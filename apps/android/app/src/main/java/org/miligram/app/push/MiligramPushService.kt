package org.miligram.app.push

import android.app.Activity
import android.content.Context
import kotlinx.coroutines.launch
import org.miligram.app.MiligramSession
import org.miligram.app.NotificationMode
import org.miligram.app.PushEndpointInfo
import org.miligram.app.R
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
        if (!message.decrypted) return
        val payload = message.content.decodeToString()
        // TDLib fetches the update; the message notification is posted via CoreEvent.MessageReceived.
        MiligramSession.scope.launch {
            val client = MiligramSession.ensureConnected(applicationContext) ?: return@launch
            runCatching { client.processPushNotification(payload) }
        }
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        MiligramSession.init(applicationContext)
        MiligramSession.updateNotificationMode(
            NotificationMode.FOREGROUND_SYNC,
            getString(R.string.notif_up_failed, reason.toString()),
        )
        MiligramSyncService.start(applicationContext)
    }

    override fun onUnregistered(instance: String) {
        MiligramSession.init(applicationContext)
        MiligramSession.updateNotificationMode(
            NotificationMode.FOREGROUND_SYNC,
            getString(R.string.notif_up_unregistered),
        )
        MiligramSyncService.start(applicationContext)
    }

    override fun onTempUnavailable(instance: String) {
        MiligramSession.updateNotificationMode(
            NotificationMode.UNIFIED_PUSH,
            getString(R.string.notif_up_temp_unavailable),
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
                    activity.getString(R.string.notif_no_distributor),
                )
                MiligramSyncService.start(activity)
                return
            }

            UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { success ->
                if (success) {
                    MiligramSession.updateNotificationMode(
                        NotificationMode.UNIFIED_PUSH,
                        activity.getString(R.string.notif_up_registering),
                    )
                    UnifiedPush.register(activity)
                } else {
                    MiligramSession.updateNotificationMode(
                        NotificationMode.FOREGROUND_SYNC,
                        activity.getString(R.string.notif_no_distributor_selected),
                    )
                    MiligramSyncService.start(activity)
                }
            }
        }
    }
}

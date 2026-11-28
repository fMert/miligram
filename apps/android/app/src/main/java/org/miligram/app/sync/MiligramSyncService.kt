package org.miligram.app.sync

import android.app.ForegroundServiceStartNotAllowedException
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.launch
import org.miligram.app.MainActivity
import org.miligram.app.MiligramSession
import org.miligram.app.NotificationMode
import org.miligram.app.R

/**
 * Fallback FOSS foreground service (`dataSync`) used automatically when no UnifiedPush
 * distributor is installed. Handles Android 14/15 `dataSync` timeout limits cleanly and
 * triggers best-effort recovery on network changes and Doze exit.
 */
class MiligramSyncService : Service() {

    private var connectivityManager: ConnectivityManager? = null
    private var networkCallbackRegistered = false
    private var dozeReceiverRegistered = false

    private val networkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            MiligramSession.requestSyncRefresh()
        }
    }

    private val dozeReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            val pm = getSystemService(PowerManager::class.java)
            if (pm != null && !pm.isDeviceIdleMode) {
                MiligramSession.requestSyncRefresh()
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        MiligramSession.init(applicationContext)
        MiligramSession.scope.launch { MiligramSession.ensureConnected(applicationContext) }
        registerRecoveryHooks()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        MiligramSession.ensureNotificationChannels(this)
        val openIntent = Intent(this, MainActivity::class.java).apply {
            this.flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pi = PendingIntent.getActivity(
            this,
            1,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(this, MiligramSession.CHANNEL_SYNC)
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setContentTitle(getString(R.string.sync_notification_title))
            .setContentText(getString(R.string.sync_notification_text))
            .setOngoing(true)
            .setSilent(true)
            .setContentIntent(pi)
            .build()

        val fgsType = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
        } else {
            0
        }
        ServiceCompat.startForeground(this, FOREGROUND_NOTIFICATION_ID, notification, fgsType)
        MiligramSession.updateNotificationMode(
            NotificationMode.FOREGROUND_SYNC,
            getString(R.string.notif_fgs_active),
        )
        MiligramSession.requestSyncRefresh()
        return START_STICKY
    }

    /** Android 14/15+ enforces a rolling time limit on `dataSync` FGS; stop cleanly instead of crashing. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        MiligramSession.updateNotificationMode(
            NotificationMode.NONE,
            getString(R.string.notif_fgs_quota),
        )
        stopSelf(startId)
    }

    override fun onDestroy() {
        unregisterRecoveryHooks()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun registerRecoveryHooks() {
        val cm = getSystemService(ConnectivityManager::class.java)
        if (cm != null && !networkCallbackRegistered) {
            val req = NetworkRequest.Builder()
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .build()
            runCatching {
                cm.registerNetworkCallback(req, networkCallback)
                connectivityManager = cm
                networkCallbackRegistered = true
            }
        }
        if (!dozeReceiverRegistered) {
            val filter = IntentFilter(PowerManager.ACTION_DEVICE_IDLE_MODE_CHANGED)
            ContextCompat.registerReceiver(
                this,
                dozeReceiver,
                filter,
                ContextCompat.RECEIVER_NOT_EXPORTED,
            )
            dozeReceiverRegistered = true
        }
    }

    private fun unregisterRecoveryHooks() {
        if (networkCallbackRegistered) {
            runCatching { connectivityManager?.unregisterNetworkCallback(networkCallback) }
            networkCallbackRegistered = false
        }
        if (dozeReceiverRegistered) {
            runCatching { unregisterReceiver(dozeReceiver) }
            dozeReceiverRegistered = false
        }
    }

    companion object {
        private const val FOREGROUND_NOTIFICATION_ID = 1001

        fun start(context: Context) {
            val intent = Intent(context, MiligramSyncService::class.java)
            try {
                ContextCompat.startForegroundService(context, intent)
            } catch (err: Throwable) {
                // Android 12+ blocks starting FGS while strictly in background.
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                    err is ForegroundServiceStartNotAllowedException
                ) {
                    MiligramSession.updateNotificationMode(
                        NotificationMode.NONE,
                        context.getString(R.string.notif_fgs_deferred),
                    )
                }
            }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, MiligramSyncService::class.java))
        }
    }
}

package dev.dioxus.main

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import android.os.ParcelFileDescriptor
import android.os.PowerManager
import android.provider.OpenableColumns
import android.system.Os
import android.system.OsConstants
import android.util.Size
import android.view.View
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.concurrent.Executors
import dev.koulouris.tailsend.R

typealias BuildConfig = dev.koulouris.tailsend.BuildConfig

class MainActivity : WryActivity() {
    private val picker = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) {
        Bridge.open(applicationContext, it)
    }
    private val askToNotify = registerForActivityResult(ActivityResultContracts.RequestPermission()) {}

    override fun onCreate(savedInstanceState: Bundle?) {
        Bridge.activity = this
        Bridge.attach(filesDir.path)
        super.onCreate(savedInstanceState)
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = true
            isAppearanceLightNavigationBars = true
        }
        // Android 15 draws every app under the system bars.
        ViewCompat.setOnApplyWindowInsetsListener(findViewById<View>(android.R.id.content)) { view, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
            )
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            WindowInsetsCompat.CONSUMED
        }
        // Back leaves the app the way Home does, so an open share keeps its window.
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                moveTaskToBack(true)
            }
        })
    }

    override fun onDestroy() {
        // The window library ends the whole process next, and Android would restart the service
        // in an empty one, with a notification for a share that is gone.
        stopService(Intent(this, ShareService::class.java))
        Bridge.activity = null
        super.onDestroy()
    }

    fun pick() = picker.launch(arrayOf("*/*"))

    fun askToNotify() {
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            askToNotify.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}

/** The calls between Rust and Android. */
object Bridge {
    @Volatile var activity: MainActivity? = null
    private val opener = Executors.newSingleThreadExecutor()

    external fun attach(folder: String)
    external fun picked(descriptor: Int, name: String, mime: String, size: Long, thumb: ByteArray?)
    external fun stop()

    private fun onScreen(action: MainActivity.() -> Unit) {
        activity?.let { it.runOnUiThread { it.action() } }
    }

    @JvmStatic fun pick() = onScreen { pick() }

    @JvmStatic fun startService() = onScreen {
        askToNotify()
        startForegroundService(Intent(this, ShareService::class.java))
    }

    @JvmStatic fun stopService(): Unit = onScreen { stopService(Intent(this, ShareService::class.java)) }

    @JvmStatic fun copy(text: String) = onScreen {
        getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("TailSend", text))
    }

    @JvmStatic fun shareLink(link: String) = onScreen {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, link)
        startActivity(Intent.createChooser(send, null))
    }

    /** Opens the files now, because the permission to read them ends with the window. */
    fun open(context: Context, uris: List<Uri>) = opener.execute {
        for (uri in uris) {
            try {
                open(context, uri)
            } catch (error: Exception) {
                android.util.Log.w("TailSend", "a chosen file could not be opened", error)
            }
        }
    }

    private fun open(context: Context, uri: Uri) {
        val resolver = context.contentResolver
        var name = "file"
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) name = it.getString(0) ?: name
        }
        val file = seekable(context, uri)
        val thumb = try {
            resolver.loadThumbnail(uri, Size(480, 480), null).let { bitmap ->
                ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.JPEG, 80, it) }.toByteArray()
            }
        } catch (_: Exception) {
            null
        }
        val size = Os.fstat(file.fileDescriptor).st_size
        picked(file.detachFd(), name, resolver.getType(uri) ?: "", size, thumb)
    }

    /** Cloud files may arrive as a one-way stream, but a resumed download has to jump. */
    private fun seekable(context: Context, uri: Uri): ParcelFileDescriptor {
        val file = context.contentResolver.openFileDescriptor(uri, "r") ?: error("no file")
        try {
            Os.lseek(file.fileDescriptor, 0, OsConstants.SEEK_SET)
            return file
        } catch (_: android.system.ErrnoException) {
            val copy = File.createTempFile("share", null, context.cacheDir)
            try {
                ParcelFileDescriptor.AutoCloseInputStream(file).use { input ->
                    copy.outputStream().use { input.copyTo(it) }
                }
                return ParcelFileDescriptor.open(copy, ParcelFileDescriptor.MODE_READ_ONLY)
            } finally {
                // The open descriptor keeps the bytes until the share lets go of them.
                copy.delete()
            }
        }
    }
}

/** Keeps the process and its network alive while a share is open. */
class ShareService : Service() {
    private var awake: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Without the window this is a new process, which has no share.
        if (Bridge.activity == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (intent?.action == STOP) {
            Bridge.stop()
            stopSelf()
            return START_NOT_STICKY
        }
        startForeground(1, notification())
        if (awake == null) {
            awake = getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "TailSend:share")
                .apply { acquire() }
        }
        // The open files live in this process, so a restarted service would have nothing to share.
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        awake?.release()
        awake = null
        super.onDestroy()
    }

    private fun notification(): Notification {
        val channel = NotificationChannel("share", "Open share", NotificationManager.IMPORTANCE_LOW)
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE
        )
        val stop = PendingIntent.getService(
            this, 1, Intent(this, ShareService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE
        )
        val icon = Icon.createWithResource(this, R.drawable.ic_share)
        return Notification.Builder(this, "share")
            .setSmallIcon(icon)
            .setContentTitle("Your share is open")
            .setContentText("Anyone with the link can save your files.")
            .setContentIntent(open)
            .setOngoing(true)
            .setForegroundServiceBehavior31()
            .addAction(Notification.Action.Builder(icon, "Stop", stop).build())
            .build()
    }

    private fun Notification.Builder.setForegroundServiceBehavior31() = apply {
        if (Build.VERSION.SDK_INT >= 31) setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
    }

    private companion object {
        const val STOP = "dev.koulouris.tailsend.STOP"
    }
}

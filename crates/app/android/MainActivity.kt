package dev.dioxus.main

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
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
import android.widget.Toast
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
    private val coverPicker = registerForActivityResult(ActivityResultContracts.GetContent()) {
        Bridge.openPicture(applicationContext, it, false)
    }
    private val photoPicker = registerForActivityResult(ActivityResultContracts.GetContent()) {
        Bridge.openPicture(applicationContext, it, true)
    }
    private val askToNotify = registerForActivityResult(ActivityResultContracts.RequestPermission()) {}

    override fun onCreate(savedInstanceState: Bundle?) {
        Bridge.activity = this
        Bridge.start(this)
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
        // On the first page back leaves the app the way Home does, which keeps the window.
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (!Bridge.back()) moveTaskToBack(true)
            }
        })
    }

    override fun onDestroy() {
        // The window library ends the whole process next. Android then starts the service again in
        // a new one, which brings the shares back.
        Bridge.activity = null
        super.onDestroy()
    }

    fun pick() = picker.launch(arrayOf("*/*"))
    fun pickCover() = coverPicker.launch("image/*")
    fun pickPhoto() = photoPicker.launch("image/*")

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
    private lateinit var context: Context
    private val opener = Executors.newSingleThreadExecutor()

    init {
        System.loadLibrary("main")
    }

    /** Whatever starts the process calls this first: the window or the service. */
    @Synchronized
    fun start(context: Context) {
        if (::context.isInitialized) return
        this.context = context.applicationContext
        attach(context.filesDir.path)
    }

    private external fun attach(folder: String)
    private external fun picked(
        uri: String, descriptor: Int, name: String, mime: String, size: Long, thumb: ByteArray?
    )
    private external fun pictured(photo: Boolean, jpeg: ByteArray)
    external fun count(): Int
    external fun stopAll()
    external fun back(): Boolean

    private fun onScreen(action: MainActivity.() -> Unit) {
        activity?.let { it.runOnUiThread { it.action() } }
    }

    @JvmStatic fun pick() = onScreen { pick() }

    @JvmStatic fun pickCover() = onScreen { pickCover() }

    @JvmStatic fun pickPhoto() = onScreen { pickPhoto() }

    @JvmStatic fun startService() = onScreen {
        askToNotify()
        startForegroundService(Intent(this, ShareService::class.java))
    }

    @JvmStatic fun refresh() {
        ShareService.running?.let { service -> service.mainExecutor.execute { service.refresh() } }
    }

    @JvmStatic fun copy(text: String) = onScreen {
        getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("TailSend", text))
    }

    @JvmStatic fun shareLink(link: String) = onScreen {
        val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, link)
        startActivity(Intent.createChooser(send, null))
    }

    @JvmStatic fun openPage(url: String) = onScreen {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        } catch (_: android.content.ActivityNotFoundException) {
            Toast.makeText(this, url, Toast.LENGTH_LONG).show()
        }
    }

    /** Opens the files now, and asks to keep the permission for after a restart. */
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
        try {
            resolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: SecurityException) {
            // Some providers never allow it. The file is shared until the process ends.
        }
        var name = "file"
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) name = it.getString(0) ?: name
        }
        val file = seekable(context, uri)
        val size = Os.fstat(file.fileDescriptor).st_size
        picked(uri.toString(), file.detachFd(), name, resolver.getType(uri) ?: "", size, thumbnail(context, uri))
    }

    /** A descriptor for a file of an earlier run, or -1 when it is gone. */
    @JvmStatic fun reopen(uri: String): Int = try {
        seekable(context, Uri.parse(uri)).detachFd()
    } catch (_: Exception) {
        -1
    }

    @JvmStatic fun release(uri: String) {
        try {
            context.contentResolver.releasePersistableUriPermission(
                Uri.parse(uri), Intent.FLAG_GRANT_READ_URI_PERMISSION
            )
        } catch (_: SecurityException) {
            // It was never granted for longer than one run.
        }
    }

    fun openPicture(context: Context, uri: Uri?, photo: Boolean) = opener.execute {
        uri?.let { thumbnail(context, it) }?.let { pictured(photo, it) }
    }

    private fun thumbnail(context: Context, uri: Uri): ByteArray? = try {
        val bitmap = context.contentResolver.loadThumbnail(uri, Size(480, 480), null)
        ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.JPEG, 80, it) }.toByteArray()
    } catch (_: Exception) {
        null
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

/** Keeps the process and its network alive while something is shared. */
class ShareService : Service() {
    private var awake: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        Bridge.start(this)
        running = this
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Android demands this soon after every start, even one that finds nothing to do.
        startForeground(1, notification())
        if (awake == null) {
            awake = getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "TailSend:share")
                .apply { acquire() }
        }
        if (intent?.action == STOP) Bridge.stopAll()
        refresh()
        return START_STICKY
    }

    fun refresh() {
        if (Bridge.count() == 0) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        } else {
            getSystemService(NotificationManager::class.java).notify(1, notification())
        }
    }

    override fun onDestroy() {
        running = null
        awake?.release()
        awake = null
        super.onDestroy()
    }

    private fun notification(): Notification {
        val channel = NotificationChannel("share", "Open shares", NotificationManager.IMPORTANCE_LOW)
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE
        )
        val stop = PendingIntent.getService(
            this, 1, Intent(this, ShareService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE
        )
        val icon = Icon.createWithResource(this, R.drawable.ic_share)
        val count = Bridge.count()
        return Notification.Builder(this, "share")
            .setSmallIcon(icon)
            .setContentTitle(if (count == 1) "Your share is open" else "$count shares are open")
            .setContentText("Anyone with the link can save the files.")
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior31()
            .addAction(Notification.Action.Builder(icon, if (count == 1) "Stop" else "Stop all", stop).build())
            .build()
    }

    private fun Notification.Builder.setForegroundServiceBehavior31() = apply {
        if (Build.VERSION.SDK_INT >= 31) setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
    }

    companion object {
        private const val STOP = "dev.koulouris.tailsend.STOP"
        @Volatile var running: ShareService? = null
    }
}

/** Opens the shares again after a restart of the phone or an update of the app. */
class RestartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val shares = File(context.filesDir, "shares").list()
        if (!shares.isNullOrEmpty()) {
            context.startForegroundService(Intent(context, ShareService::class.java))
        }
    }
}

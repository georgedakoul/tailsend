package dev.dioxus.main

import android.Manifest
import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.app.Service
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothManager
import android.bluetooth.le.AdvertiseCallback
import android.bluetooth.le.AdvertiseData
import android.bluetooth.le.AdvertiseSettings
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ComponentName
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.Icon
import android.media.ThumbnailUtils
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import android.os.ParcelFileDescriptor
import android.os.ParcelUuid
import android.os.PowerManager
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import android.system.Os
import android.system.OsConstants
import android.util.Base64
import android.util.Size
import android.view.View
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.ByteBuffer
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.concurrent.thread
import java.util.UUID
import java.util.concurrent.Executors
import dev.koulouris.tailsend.R

typealias BuildConfig = dev.koulouris.tailsend.BuildConfig

class MainActivity : WryActivity() {
    private val picker = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) {
        Bridge.open(applicationContext, it)
    }
    // The phone's own photo picker, with its albums. Unlike a gallery app it lets a share keep its
    // files after a restart.
    private val mediaPicker = registerForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) {
        Bridge.open(applicationContext, it)
    }
    private val coverPicker = registerForActivityResult(ActivityResultContracts.GetContent()) {
        Bridge.openPicture(applicationContext, it, false)
    }
    private val photoPicker = registerForActivityResult(ActivityResultContracts.GetContent()) {
        Bridge.openPicture(applicationContext, it, true)
    }
    private val folderPicker = registerForActivityResult(ActivityResultContracts.OpenDocumentTree()) {
        Bridge.folderPicked(it?.toString() ?: "")
    }
    private val askForBluetooth =
        registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { answers ->
            if (answers.values.all { it }) Bridge.startNearby()
            else Bridge.signalTrouble(Bridge.say("TailSend may not use Bluetooth. You can allow it in the phone's settings."), true)
        }
    private val askToNotify = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        // The open share said so before it was allowed to.
        Bridge.refresh()
    }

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
        // A window that is only rebuilt was given its link before.
        if (savedInstanceState == null) intent.dataString?.let(Bridge::opened)
        // On the first page back leaves the app the way Home does, which keeps the window.
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                if (!Bridge.back()) moveTaskToBack(true)
            }
        })
    }

    override fun onStart() {
        super.onStart()
        Bridge.visible(true)
        // Whatever they said is on the screen now. The one of the open shares stays.
        getSystemService(NotificationManager::class.java).cancelAll()
    }

    override fun onStop() {
        super.onStop()
        Bridge.visible(false)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.dataString?.let(Bridge::opened)
    }

    override fun onDestroy() {
        // The window library ends the whole process next. Android then starts the service again in
        // a new one, which brings the shares back.
        Bridge.activity = null
        super.onDestroy()
    }

    fun pick() = picker.launch(arrayOf("*/*"))
    fun pickMedia() = mediaPicker.launch(
        PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)
    )
    fun pickCover() = coverPicker.launch("image/*")
    fun pickPhoto() = photoPicker.launch("image/*")

    fun pickFolder() = folderPicker.launch(null)

    fun askForBluetooth() = askForBluetooth.launch(Nearby.needed)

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
        val languages = context.resources.configuration.locales
        attach(context.filesDir.path, (0 until languages.size()).joinToString(",") { languages[it].toLanguageTag() })
    }

    private external fun attach(folder: String, languages: String)
    external fun say(text: String, n: Int = 1): String
    external fun lookForNews()
    private external fun picked(
        uri: String, descriptor: Int, name: String, mime: String, size: Long, thumb: ByteArray?
    )
    private external fun pictured(photo: Boolean, jpeg: ByteArray)
    external fun count(): Int
    external fun stopAll()
    external fun back(): Boolean
    external fun visible(visible: Boolean)
    external fun opened(url: String)
    external fun folderPicked(folder: String)
    external fun noticed(number: ByteArray)
    external fun signalTrouble(reason: String, off: Boolean)
    external fun nearby(): Boolean
    external fun hide()
    external fun wakeChanged(wake: String)
    external fun woken()

    private fun onScreen(action: MainActivity.() -> Unit) {
        activity?.let { it.runOnUiThread { it.action() } }
    }

    @JvmStatic fun pick() = onScreen { pick() }

    @JvmStatic fun pickMedia() = onScreen { pickMedia() }

    @JvmStatic fun pickCover() = onScreen { pickCover() }

    @JvmStatic fun pickPhoto() = onScreen { pickPhoto() }

    @JvmStatic fun startService() = onScreen {
        askToNotify()
        startForegroundService(Intent(this, ShareService::class.java))
    }

    @JvmStatic fun refresh() {
        ShareService.running?.let { service -> service.mainExecutor.execute { service.refresh() } }
    }

    @JvmStatic fun pickFolder() = onScreen { pickFolder() }

    @JvmStatic fun startSignal(number: String) {
        Nearby.number = number
        if (Nearby.allowed(context)) startNearby() else onScreen { askForBluetooth() }
    }

    /** Being visible lasts while the service runs, and shows in its notification. */
    fun startNearby() = context.mainExecutor.execute {
        Nearby.start(context)
        try {
            context.startForegroundService(Intent(context, ShareService::class.java))
        } catch (error: IllegalStateException) {
            // From the background Android may refuse. Then it lasts until the process ends.
            android.util.Log.w("TailSend", "staying visible", error)
        }
    }

    @JvmStatic fun stopSignal() = context.mainExecutor.execute { Nearby.stop() }

    @JvmStatic fun askToNotify() = onScreen { askToNotify() }

    @JvmStatic fun mayNotify(): Boolean =
        context.getSystemService(NotificationManager::class.java).areNotificationsEnabled()

    @JvmStatic fun allowNotices() = onScreen {
        startActivity(
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName)
        )
    }

    @JvmStatic fun planNews(minutes: String) = NewsJob.plan(context, minutes.toLong())

    /** A phone without Google services has nothing to be woken by, and looks for news by itself. */
    private fun messaging(action: (FirebaseMessaging) -> Unit) {
        try {
            action(FirebaseMessaging.getInstance())
        } catch (error: Exception) {
            android.util.Log.w("TailSend", "waking is not possible", error)
        }
    }

    @JvmStatic fun askForWake() = messaging { it.token.addOnSuccessListener(opener, ::wakeChanged) }

    @JvmStatic fun forgetWake() = messaging { it.deleteToken().addOnSuccessListener(opener) { wakeChanged("") } }

    @JvmStatic fun forgetNews() = NewsJob.forget(context)

    @JvmStatic fun notify(
        channel: String, channelName: String, title: String, text: String, link: String, photo: String
    ) {
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(channel, channelName, NotificationManager.IMPORTANCE_DEFAULT)
        )
        val intent = Intent(context, MainActivity::class.java)
        if (link.isNotEmpty()) intent.setAction(Intent.ACTION_VIEW).setData(Uri.parse(link))
        val open = PendingIntent.getActivity(context, link.hashCode(), intent, PendingIntent.FLAG_IMMUTABLE)
        val message = Notification.Builder(context, channel)
            .setSmallIcon(Icon.createWithResource(context, R.drawable.ic_share))
            .setLargeIcon(face(photo))
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(Notification.BigTextStyle().bigText(text))
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        manager.notify(title.hashCode(), message)
    }

    /** The photo of a person, which came from their device and may be anything. */
    private fun face(base64: String): Bitmap? = try {
        val jpeg = Base64.decode(base64, Base64.DEFAULT)
        val about = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size, about)
        // A small file can unfold into more pixels than the phone has memory for.
        val fits = about.outWidth.toLong() * about.outHeight in 1..4_000_000
        if (fits) ThumbnailUtils.extractThumbnail(BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size), 256, 256) else null
    } catch (_: IllegalArgumentException) {
        null
    }

    /**
     * Creates a file in Downloads, or in a folder the person picked. Returns "descriptor place", or
     * "- reason".
     */
    @JvmStatic fun create(folder: String, name: String, mime: String): String {
        val resolver = context.contentResolver
        val type = mime.ifEmpty { "application/octet-stream" }
        return try {
            val place = if (folder.isEmpty()) {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, name)
                    put(MediaStore.Downloads.MIME_TYPE, type)
                    put(MediaStore.Downloads.RELATIVE_PATH, "Download/TailSend")
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            } else {
                val tree = Uri.parse(folder)
                val parent = DocumentsContract.buildDocumentUriUsingTree(
                    tree, DocumentsContract.getTreeDocumentId(tree)
                )
                DocumentsContract.createDocument(resolver, parent, type, name)
            } ?: return "- the file could not be created"
            val file = resolver.openFileDescriptor(place, "w") ?: return "- the file could not be opened"
            "${file.detachFd()} $place"
        } catch (error: Exception) {
            "- ${error.message ?: "the file could not be created"}"
        }
    }

    /** Shows a finished file to other apps. */
    @JvmStatic fun keep(place: String) {
        val uri = Uri.parse(place)
        if (uri.authority != MediaStore.AUTHORITY) return
        val done = ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }
        context.contentResolver.update(uri, done, null, null)
    }

    @JvmStatic fun discard(place: String) {
        val uri = Uri.parse(place)
        try {
            if (uri.authority == MediaStore.AUTHORITY) context.contentResolver.delete(uri, null, null)
            else DocumentsContract.deleteDocument(context.contentResolver, uri)
        } catch (_: Exception) {
            // The folder may be gone by now, and the unfinished file with it.
        }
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
        if (uri.authority == MediaStore.AUTHORITY && uri.pathSegments.firstOrNull()?.startsWith("picker") == true) {
            name = nameByDate(resolver, uri, name)
        }
        val file = seekable(context, uri)
        val size = Os.fstat(file.fileDescriptor).st_size
        picked(uri.toString(), file.detachFd(), name, resolver.getType(uri) ?: "", size, thumbnail(context, uri))
    }

    /** The photo picker keeps real names to itself and gives a number, which would tell nobody anything. */
    private fun nameByDate(resolver: ContentResolver, uri: Uri, name: String): String {
        val taken = resolver.query(uri, arrayOf(MediaStore.MediaColumns.DATE_TAKEN), null, null, null)?.use {
            if (it.moveToFirst() && !it.isNull(0)) it.getLong(0) else null
        } ?: return name
        val kind = if (resolver.getType(uri)?.startsWith("video/") == true) "VID" else "IMG"
        val date = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.ROOT).format(Date(taken))
        return "${kind}_$date.${name.substringAfterLast('.', "jpg")}"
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

/** Sends a service number over Bluetooth and hears those of other people. */
object Nearby {
    /** 32 hex digits. The first twelve are the same for everyone who uses TailSend. */
    var number = ""
    private var bluetooth: BluetoothAdapter? = null

    val needed = if (Build.VERSION.SDK_INT >= 31) {
        arrayOf(Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_ADVERTISE)
    } else {
        arrayOf(Manifest.permission.ACCESS_FINE_LOCATION)
    }

    fun allowed(context: Context) =
        needed.all { context.checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }

    private val sending = object : AdvertiseCallback() {
        // Some phones can hear but not send. They still find others.
        override fun onStartFailure(errorCode: Int) {
            android.util.Log.w("TailSend", "sending over Bluetooth failed with $errorCode")
        }
    }

    private val hearing = object : ScanCallback() {
        override fun onScanResult(callbackType: Int, result: ScanResult) {
            result.scanRecord?.serviceUuids?.forEach {
                val bytes = ByteBuffer.allocate(16)
                bytes.putLong(it.uuid.mostSignificantBits).putLong(it.uuid.leastSignificantBits)
                Bridge.noticed(bytes.array())
            }
        }

        override fun onScanFailed(errorCode: Int) {
            Bridge.signalTrouble(Bridge.say("Bluetooth did not start. Turn it off and on, then try again.") + " ($errorCode)", false)
        }
    }

    @SuppressLint("MissingPermission")
    fun start(context: Context) {
        stop()
        val adapter = context.getSystemService(BluetoothManager::class.java)?.adapter
        if (adapter == null || !adapter.isEnabled) {
            // The service hears when it is turned on.
            Bridge.signalTrouble(Bridge.say("Bluetooth is off. Turn it on to be visible."), false)
            return
        }
        bluetooth = adapter
        val service = ParcelUuid(uuid(number))
        val mask = ParcelUuid(uuid("f".repeat(12) + "0".repeat(20)))
        adapter.bluetoothLeAdvertiser?.startAdvertising(
            AdvertiseSettings.Builder()
                .setAdvertiseMode(AdvertiseSettings.ADVERTISE_MODE_LOW_POWER)
                .setConnectable(false)
                .build(),
            AdvertiseData.Builder().addServiceUuid(service).build(),
            sending
        )
        adapter.bluetoothLeScanner?.startScan(
            listOf(ScanFilter.Builder().setServiceUuid(service, mask).build()),
            ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_POWER).build(),
            hearing
        )
    }

    @SuppressLint("MissingPermission")
    fun stop() {
        val adapter = bluetooth ?: return
        bluetooth = null
        try {
            adapter.bluetoothLeAdvertiser?.stopAdvertising(sending)
            adapter.bluetoothLeScanner?.stopScan(hearing)
        } catch (_: IllegalStateException) {
            // Bluetooth was turned off meanwhile, which stopped both.
        }
    }

    private fun uuid(digits: String) =
        UUID(digits.take(16).toULong(16).toLong(), digits.drop(16).toULong(16).toLong())
}

/** Keeps the process and its network alive while something is shared or the person is visible nearby. */
class ShareService : Service() {
    private var awake: PowerManager.WakeLock? = null
    private val bluetooth = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val state = intent.getIntExtra(BluetoothAdapter.EXTRA_STATE, BluetoothAdapter.ERROR)
            if (state == BluetoothAdapter.STATE_ON && Bridge.nearby() && Nearby.number.isNotEmpty()) {
                Bridge.signalTrouble("", false)
                Bridge.startNearby()
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        Bridge.start(this)
        running = this
        registerReceiver(bluetooth, IntentFilter(BluetoothAdapter.ACTION_STATE_CHANGED))
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Android demands this soon after every start, even one that finds nothing to do.
        show()
        if (intent?.action == STOP) Bridge.stopAll()
        if (intent?.action == HIDE) Bridge.hide()
        refresh()
        return START_STICKY
    }

    /** Each task has a type of its own, and Android checks what an app may do for each. */
    private fun show() {
        if (Build.VERSION.SDK_INT < 34) return startForeground(1, notification())
        var type = 0
        if (Bridge.nearby() && Nearby.allowed(this)) type = ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
        if (Bridge.count() > 0 || type == 0) type = type or ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
        startForeground(1, notification(), type)
    }

    fun refresh() {
        val sharing = Bridge.count() > 0
        if (sharing && awake == null) {
            awake = getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "TailSend:share")
                .apply { acquire() }
        } else if (!sharing) {
            // Being visible needs no processor. Bluetooth wakes the phone when it hears someone.
            awake?.release()
            awake = null
        }
        if (sharing || Bridge.nearby()) return show()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        running = null
        unregisterReceiver(bluetooth)
        awake?.release()
        awake = null
        super.onDestroy()
    }

    private fun notification(): Notification {
        val channel = NotificationChannel("share", Bridge.say("Open shares"), NotificationManager.IMPORTANCE_LOW)
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE
        )
        val icon = Icon.createWithResource(this, R.drawable.ic_share)
        val count = Bridge.count()
        val sharing = count > 0 || !Bridge.nearby()
        val end = PendingIntent.getService(
            this, 1, Intent(this, ShareService::class.java).setAction(if (sharing) STOP else HIDE),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        val button = when {
            !sharing -> Bridge.say("Turn off")
            count == 1 -> Bridge.say("Stop")
            else -> Bridge.say("Stop all")
        }
        return Notification.Builder(this, "share")
            .setSmallIcon(icon)
            .setContentTitle(
                if (sharing) Bridge.say("Your share is open|{n} shares are open", count)
                else Bridge.say("You are visible nearby")
            )
            .setContentText(
                if (sharing) Bridge.say("Anyone with the link can save the files.")
                else Bridge.say("People around you with TailSend can find you by name.")
            )
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior31()
            .addAction(Notification.Action.Builder(icon, button, end).build())
            .build()
    }

    private fun Notification.Builder.setForegroundServiceBehavior31() = apply {
        if (Build.VERSION.SDK_INT >= 31) setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
    }

    companion object {
        private const val STOP = "dev.koulouris.tailsend.STOP"
        private const val HIDE = "dev.koulouris.tailsend.HIDE"
        @Volatile var running: ShareService? = null
    }
}

/** Opens the shares again, and is visible again, after a restart of the phone or an update of the app. */
class RestartReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        Bridge.start(context)
        if (Bridge.count() > 0 || Bridge.nearby()) {
            context.startForegroundService(Intent(context, ShareService::class.java))
        }
    }
}

/**
 * Looks for news from friends now and then while the app is closed. No server knows who is friends
 * with whom, so none could tell the phone. Android decides when, at most every 15 minutes.
 */
class NewsJob : JobService() {
    override fun onStartJob(job: JobParameters): Boolean {
        Bridge.start(this)
        thread {
            Bridge.lookForNews()
            jobFinished(job, false)
        }
        return true
    }

    override fun onStopJob(job: JobParameters) = false

    companion object {
        private const val ID = 2

        fun plan(context: Context, minutes: Long) {
            val jobs = context.getSystemService(JobScheduler::class.java)
            // Planning it again would start the wait from the beginning.
            if (jobs.getPendingJob(ID)?.intervalMillis == minutes * 60_000) return
            jobs.schedule(
                JobInfo.Builder(ID, ComponentName(context, NewsJob::class.java))
                    .setPeriodic(minutes * 60_000)
                    .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                    .setPersisted(true)
                    .build()
            )
        }

        fun forget(context: Context) = context.getSystemService(JobScheduler::class.java).cancel(ID)
    }
}

/** A friend's device wakes this phone when it has a folder for it. The message itself says nothing. */
class WakeService : FirebaseMessagingService() {
    override fun onNewToken(token: String) {
        Bridge.start(this)
        Bridge.wakeChanged(token)
    }

    override fun onMessageReceived(message: RemoteMessage) {
        Bridge.start(this)
        Bridge.woken()
    }
}

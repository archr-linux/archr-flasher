// SPDX-License-Identifier: GPL-3.0-or-later
package com.archr.flasher

import android.app.Activity
import android.app.PendingIntent
import android.content.Intent
import android.hardware.usb.*
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.provider.OpenableColumns
import android.view.WindowManager
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import me.jahnen.libaums.core.driver.BlockDeviceDriverFactory
import me.jahnen.libaums.core.usb.UsbCommunicationFactory
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.Executors

private typealias Report = Map<String, Any>

@TauriPlugin
class ReaderPlugin(private val activity: Activity) : Plugin(activity) {
    private val worker = Executors.newSingleThreadExecutor()
    private val manager = activity.getSystemService(UsbManager::class.java)
    private val network = activity.getSystemService(ConnectivityManager::class.java)

    private fun interfaces(device: UsbDevice) =
        (0 until device.interfaceCount).map(device::getInterface).filter {
            it.interfaceClass == UsbConstants.USB_CLASS_MASS_STORAGE &&
                it.interfaceSubclass == 6 && it.interfaceProtocol == 80
        }

    private fun devices() = manager?.deviceList?.values.orEmpty().filter { interfaces(it).isNotEmpty() }

    @Command
    fun permission(invoke: Invoke) {
        val id = invoke.getArgs().getString("arg")
        val device = devices().find { it.deviceId.toString() == id } ?: return invoke.reject("missing")
        val intent = Intent("com.archr.flasher.USB_PERMISSION").setPackage(activity.packageName)
        val result = PendingIntent.getBroadcast(activity, device.deviceId, intent, PendingIntent.FLAG_IMMUTABLE)
        manager.requestPermission(device, result)
        invoke.resolveObject(true)
    }

    // Probe only on request. Never keep a handle open while the user chooses a slot.
    private fun probe(device: UsbDevice, intf: UsbInterface, base: Report): List<Report> {
        val endpoints = (0 until intf.endpointCount).map(intf::getEndpoint)
        fun bulk(direction: Int) = endpoints.first {
            it.direction == direction && it.type == UsbConstants.USB_ENDPOINT_XFER_BULK
        }
        val usb = UsbCommunicationFactory.createUsbCommunication(
            manager, device, intf, bulk(UsbConstants.USB_DIR_OUT), bulk(UsbConstants.USB_DIR_IN)
        )
        return usb.use {
            val max = ByteArray(1)
            val last = runCatching { usb.controlTransfer(0xa1, 0xfe, 0, intf.id, max, 1) }
                .getOrDefault(0).let { if (it == 1) max[0].toInt().coerceIn(0, 15) else 0 }
            (0..last).map { lun ->
                val slot = base + ("slot" to "USB ${intf.id} · LUN $lun")
                try {
                    val disk = BlockDeviceDriverFactory.createBlockDevice(usb, lun.toByte())
                    disk.init()
                    // libaums 0.10 exposes the last LBA from READ CAPACITY(10).
                    val lba = disk.blocks and 0xffffffffL
                    require(lba in 1..0xfffffffeL && disk.blockSize in listOf(512, 1024, 2048, 4096))
                    val sector = ByteBuffer.allocate(disk.blockSize)
                    disk.read(0L, sector)
                    val partitions = if (sector.get(510) == 0x55.toByte() && sector.get(511) == 0xaa.toByte())
                        (0..3).count { sector.get(450 + 16 * it).toInt() != 0 } else 0
                    slot + mapOf("capacity" to (lba + 1) * disk.blockSize, "partitions" to partitions)
                } catch (_: Exception) { slot + ("error" to true) }
            }
        }
    }

    @Command
    fun readers(invoke: Invoke) {
        val args = invoke.getArgs()
        val scan = args.optString("arg") == "scan"
        val pilot = args.optBoolean("pilot")
        worker.execute {
            try {
                val rows = devices().flatMap { device ->
                    val permitted = manager.hasPermission(device)
                    val base = mapOf("id" to device.deviceId.toString(),
                        "name" to (device.productName ?: "USB SD"), "granted" to permitted)
                    if (!permitted || !scan) listOf(base)
                    else interfaces(device).flatMap { intf ->
                        try { probe(device, intf, base) }
                        catch (_: Exception) { listOf(base + ("error" to true)) }
                    }
                }
                invoke.resolveObject(mapOf("readers" to rows, "demo" to pilot))
            } catch (_: Exception) { invoke.reject("missing") }
        }
    }

    @Command
    fun pick(invoke: Invoke) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        startActivityForResult(invoke, intent, "picked")
    }

    @ActivityCallback
    fun picked(invoke: Invoke, result: ActivityResult) {
        val uri = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || uri == null) return invoke.reject("dismissed")
        val args = invoke.getArgs()
        val root = File(args.getString("root"))
        val panel = args.getString("arg") == "panel"
        worker.execute {
            val tmp = File(root, "import.tmp")
            try {
                val resolver = activity.contentResolver
                val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                    ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: return@execute invoke.reject("invalid")
                val suffix = if (panel) listOf(".dtbo") else listOf(".img", ".img.gz", ".img.xz")
                val ext = suffix.firstOrNull { name.endsWith(it, ignoreCase = true) }
                    ?.substringAfterLast('.') ?: return@execute invoke.reject("invalid")
                // Never construct a local path from a provider's display name.
                val limit = if (panel) 4L shl 20 else minOf(root.usableSpace - (8L shl 20), 32_000_000_000L)
                requireNotNull(resolver.openInputStream(uri)).use { input ->
                    tmp.outputStream().use { output ->
                        val buf = ByteArray(256 * 1024)
                        var count = 0L
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            count += n
                            if (count > limit) return@execute invoke.reject(if (panel) "overlay" else "space")
                            output.write(buf, 0, n)
                        }
                        output.fd.sync()
                    }
                }
                check(tmp.renameTo(File(root, "selected.$ext")))
                invoke.resolveObject(mapOf("name" to name, "ext" to ext))
            } catch (_: Exception) { invoke.reject("invalid") }
            finally { tmp.delete() }
        }
    }

    @Command
    fun generator(invoke: Invoke) {
        try {
            activity.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://arch-r.io/overlay-generator/")))
            invoke.resolveObject(true)
        } catch (_: Exception) { invoke.reject("network") }
    }

    @Command
    fun wifi(invoke: Invoke) {
        invoke.resolveObject(network.getNetworkCapabilities(network.activeNetwork)
            ?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true)
    }

    @Command
    fun begin(invoke: Invoke) {
        if (invoke.getArgs().getBoolean("wifi")) {
            val active = network.activeNetwork ?: return invoke.reject("wifi")
            if (network.getNetworkCapabilities(active)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) != true ||
                !network.bindProcessToNetwork(active)) return invoke.reject("wifi")
        }
        activity.runOnUiThread { activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
        invoke.resolveObject(true)
    }

    @Command
    fun end(invoke: Invoke) {
        network.bindProcessToNetwork(null)
        activity.runOnUiThread { activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
        invoke.resolveObject(true)
    }

    @Command
    fun finish(invoke: Invoke) {
        invoke.resolveObject(true)
        activity.finish()
    }
}

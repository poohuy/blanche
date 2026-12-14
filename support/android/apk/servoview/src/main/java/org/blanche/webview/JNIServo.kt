/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
package org.blanche.webview

import android.content.Context
import android.util.Size
import android.view.Surface
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch

/** Maps /ports/blanche API */
internal object JNIServo {
    // All native windows share one Servo engine bound to this rendering thread.
    val dispatcher = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
    private val renderScope = CoroutineScope(dispatcher)
    private val nextView = AtomicLong()
    fun newViewId(): Long = nextView.incrementAndGet()

    fun wakeup() {
        renderScope.launch { performUpdates() }
    }

    fun dispose(viewId: Long) {
        renderScope.launch { closeView(viewId) }
    }

    init {
        System.loadLibrary("blanche")
    }

    external fun init(
        viewId: Long,
        context: Context,
        args: String?,
        url: String?,
        logStr: String?,
        experimentalMode: Boolean,
        callbacks: Callbacks,
    )

    external fun addPlatformWindow(
        viewId: Long,
        size: Size,
        density: Float,
        surface: Surface,
    )

    private external fun performUpdates()

    private external fun closeView(viewId: Long)

    external fun resize(viewId: Long, size: Size)

    external fun reload(viewId: Long)

    external fun stop(viewId: Long)

    external fun resolveLocalNetwork(viewId: Long, id: Long, allowed: Boolean)

    external fun goBack(viewId: Long)

    external fun goForward(viewId: Long)

    external fun loadUri(viewId: Long, uri: String)

    external fun keydown(viewId: Long, keycode: Int, unicode: Int)

    external fun keyup(viewId: Long, keycode: Int, unicode: Int)

    external fun touchDown(viewId: Long, x: Float, y: Float, pointer_id: Int)

    external fun touchMove(viewId: Long, x: Float, y: Float, pointer_id: Int)

    external fun touchUp(viewId: Long, x: Float, y: Float, pointer_id: Int)

    external fun touchCancel(viewId: Long, x: Float, y: Float, pointer_id: Int)

    external fun pausePainting(viewId: Long)

    external fun setExperimentalMode(viewId: Long, enable: Boolean)

    external fun doFrame(viewId: Long)

    interface Callbacks {
        fun onAlert(message: String)

        fun onLocalNetworkRequest(id: Long, message: String)

        fun onLoadStarted()

        fun onLoadEnded()

        fun onTitleChanged(title: String)

        fun onUrlChanged(url: String)

        fun onHistoryChanged(canGoBack: Boolean, canGoForward: Boolean)

        fun onImeShow(password: Boolean)

        fun onImeHide()
    }
}

/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
package org.blanche.webview

import android.app.AlertDialog
import android.content.Context
import android.text.InputType
import android.util.Size
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.AndroidExternalSurface
import androidx.compose.foundation.focusable
import androidx.compose.foundation.interaction.Interaction
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.nativeKeyCode
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInteropFilter
import androidx.compose.ui.node.ModifierNodeElement
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.PlatformTextInputModifierNode
import androidx.compose.ui.platform.establishTextInputSession
import kotlin.coroutines.EmptyCoroutineContext
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch

@Composable
fun Servo(
    experimentalModeEnabled: Boolean,
    args: String?,
    initialUrl: String?,
    logStr: String?,
    onLoadingStateChange: (LoadingState) -> Unit,
    onTitleChange: (String) -> Unit,
    onUrlChange: (String) -> Unit,
    onAlert: (String) -> Unit,
    navigator: ServoNavigator,
    modifier: Modifier = Modifier,
    onInitializationError: (String) -> Unit = onAlert,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var keyboardSession by remember { mutableStateOf<KeyboardSession?>(null) }
    val networkRequests = remember { mutableStateListOf<Pair<Long, String>>() }
    val servo = remember {
        Servo(
            scope = scope,
            navigator = navigator,
            onImeShow = { password -> keyboardSession = KeyboardSession(password) },
            onImeHide = { keyboardSession = null },
            onLoadingStateChange = onLoadingStateChange,
            onTitleChange = onTitleChange,
            onUrlChange = onUrlChange,
            onAlert = onAlert,
            onLocalNetworkRequest = { id, message -> networkRequests.add(id to message) },
        )
    }

    DisposableEffect(servo) {
        servo.attach(context, args, initialUrl, logStr, experimentalModeEnabled, onInitializationError)
        onDispose { servo.dispose() }
    }

    for (request in networkRequests) {
        key(request.first) {
            LaunchedEffect(servo) {
                delay(60_000)
                servo.resolveLocalNetwork(request.first, false)
                networkRequests.remove(request)
            }
        }
    }

    networkRequests.firstOrNull()?.let { request ->
        DisposableEffect(servo, request.first) {
            var answered = false
            fun answer(allow: Boolean) {
                if (!answered) {
                    answered = true
                    servo.resolveLocalNetwork(request.first, allow)
                    networkRequests.remove(request)
                }
            }
            val dialog = AlertDialog.Builder(context)
                .setMessage(request.second)
                .setPositiveButton(android.R.string.ok) { _, _ -> answer(true) }
                .setNegativeButton(android.R.string.cancel) { _, _ -> answer(false) }
                .setOnCancelListener { answer(false) }
                .show()
            onDispose {
                dialog.dismiss()
                answer(false)
            }
        }
    }

    LaunchedEffect(Unit) {
        while (true) {
            withFrameNanos { servo.onDoFrame() }
        }
    }
    LaunchedEffect(servo, navigator) { navigator.consumeNavigationEvents(servo) }
    BackHandler(enabled = navigator.canGoBack) { navigator.back() }
    LaunchedEffect(experimentalModeEnabled) { servo.setExperimentalMode(experimentalModeEnabled) }

    val resources = LocalResources.current
    val focusRequester = remember { FocusRequester() }
    AndroidExternalSurface(
        modifier =
            modifier
                .focusRequester(focusRequester)
                .focusable()
                .then(SoftKeyboard(keyboardSession))
                .onKeyEvent { keyEvent ->
                    when (keyEvent.type) {
                        KeyEventType.KeyDown if keyEvent.key != Key.Back -> {
                            servo.onKeyDown(
                                keyEvent.key.nativeKeyCode,
                                keyEvent.nativeKeyEvent,
                            )
                            true
                        }

                        KeyEventType.KeyUp if keyEvent.key != Key.Back -> {
                            servo.onKeyUp(
                                keyEvent.key.nativeKeyCode,
                                keyEvent.nativeKeyEvent,
                            )
                            true
                        }

                        else -> false
                    }
                }
                .pointerInteropFilter(null) { motionEvent ->
                    focusRequester.requestFocus()

                    val action = motionEvent.actionMasked
                    val pointerIndex = motionEvent.actionIndex
                    val pointerId = motionEvent.getPointerId(pointerIndex)
                    val x = motionEvent.getX(pointerIndex)
                    val y = motionEvent.getY(pointerIndex)

                    when (action) {
                        MotionEvent.ACTION_DOWN,
                        MotionEvent.ACTION_POINTER_DOWN -> servo.touchDown(x, y, pointerId)
                        MotionEvent.ACTION_MOVE -> servo.touchMove(x, y, pointerId)
                        MotionEvent.ACTION_UP,
                        MotionEvent.ACTION_POINTER_UP -> servo.touchUp(x, y, pointerId)
                        MotionEvent.ACTION_CANCEL -> servo.touchCancel(x, y, pointerId)
                    }

                    true
                },
    ) {
        onSurface { surface, width, height ->
            servo.addPlatformWindow(Size(width, height), resources.displayMetrics.density, surface)

            surface.onChanged { width, height -> servo.resize(Size(width, height)) }

            surface.onDestroyed {
                networkRequests.clear()
                servo.pausePainting()
            }
        }
    }
}

enum class LoadingState {
    Loading,
    Finished,
}

@Stable
class ServoNavigator {
    private sealed interface NavigationEvent : Interaction {
        data class Navigate(val uri: String) : NavigationEvent

        data object Back : NavigationEvent

        data object Forward : NavigationEvent

        data object Reload : NavigationEvent

        data object Stop : NavigationEvent
    }

    private val coroutineScope = CoroutineScope(EmptyCoroutineContext)
    private val navigationEvents = MutableSharedFlow<NavigationEvent>()

    internal suspend fun consumeNavigationEvents(servo: Servo) {
        navigationEvents.collect { navigationEvent ->
            when (navigationEvent) {
                is NavigationEvent.Navigate -> servo.loadUri(navigationEvent.uri)
                NavigationEvent.Back -> servo.goBack()
                NavigationEvent.Forward -> servo.goForward()
                NavigationEvent.Reload -> servo.reload()
                NavigationEvent.Stop -> servo.stop()
            }
        }
    }

    var canGoBack by mutableStateOf(false)
        internal set

    var canGoForward by mutableStateOf(false)
        internal set

    fun navigate(uri: String) {
        coroutineScope.launch { navigationEvents.emit(NavigationEvent.Navigate(uri)) }
    }

    fun back() {
        coroutineScope.launch { navigationEvents.emit(NavigationEvent.Back) }
    }

    fun forward() {
        coroutineScope.launch { navigationEvents.emit(NavigationEvent.Forward) }
    }

    fun reload() {
        coroutineScope.launch { navigationEvents.emit(NavigationEvent.Reload) }
    }

    fun stop() {
        coroutineScope.launch { navigationEvents.emit(NavigationEvent.Stop) }
    }
}

// A newly focused field needs a fresh input connection even when its kind is unchanged.
private class KeyboardSession(private val password: Boolean) {
    fun configureEditor(editor: EditorInfo) {
        // A keyboard may receive personal information in any web field.
        editor.imeOptions = editor.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
        if (password) {
            editor.inputType = InputType.TYPE_CLASS_TEXT or
                InputType.TYPE_TEXT_VARIATION_PASSWORD or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
    }
}

private data class SoftKeyboard(val session: KeyboardSession?) :
    ModifierNodeElement<SoftKeyboardNode>() {
    override fun create() = SoftKeyboardNode(session)

    override fun update(node: SoftKeyboardNode) {
        node.update(session)
    }
}

private class SoftKeyboardNode(private var session: KeyboardSession?) : Modifier.Node(), PlatformTextInputModifierNode {
    private var textInputSessionJob: Job? = null

    override fun onAttach() = update(session)

    fun update(newSession: KeyboardSession?) {
        session = newSession
        if (!isAttached) return
        textInputSessionJob?.cancel()
        if (newSession != null) {
            textInputSessionJob = coroutineScope.launch {
                establishTextInputSession {
                    startInputMethod { editor ->
                        newSession.configureEditor(editor)
                        BaseInputConnection(view, true)
                    }
                }
            }
        }
    }
}

internal class Servo(
    private val scope: CoroutineScope,
    navigator: ServoNavigator,
    onImeShow: (Boolean) -> Unit,
    onImeHide: () -> Unit,
    onLoadingStateChange: (LoadingState) -> Unit,
    onTitleChange: (String) -> Unit,
    onUrlChange: (String) -> Unit,
    onAlert: (String) -> Unit,
    onLocalNetworkRequest: (Long, String) -> Unit,
) {
    private val id = JNIServo.newViewId()
    private val glDispatcher = JNIServo.dispatcher
    private val servoCallbacks =
        Callbacks(
            scope,
            navigator,
            onImeShow,
            onImeHide,
            onLoadingStateChange,
            onTitleChange,
            onUrlChange,
            onAlert,
            onLocalNetworkRequest,
        )

    fun attach(
        context: Context,
        args: String?,
        url: String?,
        logStr: String?,
        experimentalMode: Boolean,
        onInitializationError: (String) -> Unit,
    ) {
        scope.launch(glDispatcher) {
            try {
                JNIServo.init(
                    id,
                    context,
                    args,
                    url,
                    logStr,
                    experimentalMode,
                    servoCallbacks,
                )
            } catch (error: RuntimeException) {
                scope.launch { onInitializationError(error.message ?: "Cannot start the browser window") }
            }
        }
    }

    fun dispose() = JNIServo.dispose(id)

    fun addPlatformWindow(
        size: Size,
        density: Float,
        surface: Surface,
    ) {
        scope.launch(glDispatcher) {
            JNIServo.addPlatformWindow(
                id,
                size,
                density,
                surface,
            )
        }
    }

    fun resize(size: Size) {
        scope.launch(glDispatcher) { JNIServo.resize(id, size) }
    }

    fun reload() {
        scope.launch(glDispatcher) { JNIServo.reload(id) }
    }

    fun stop() {
        scope.launch(glDispatcher) { JNIServo.stop(id) }
    }

    fun resolveLocalNetwork(requestId: Long, allowed: Boolean) {
        scope.launch(glDispatcher) { JNIServo.resolveLocalNetwork(id, requestId, allowed) }
    }

    fun goBack() {
        scope.launch(glDispatcher) { JNIServo.goBack(id) }
    }

    fun goForward() {
        scope.launch(glDispatcher) { JNIServo.goForward(id) }
    }

    fun loadUri(uri: String) {
        scope.launch(glDispatcher) { JNIServo.loadUri(id, uri) }
    }

    fun onKeyDown(keyCode: Int, event: KeyEvent) {
        scope.launch(glDispatcher) { JNIServo.keydown(id, keyCode, event.unicodeChar) }
    }

    fun onKeyUp(keyCode: Int, event: KeyEvent) {
        scope.launch(glDispatcher) { JNIServo.keyup(id, keyCode, event.unicodeChar) }
    }

    fun touchDown(x: Float, y: Float, pointerId: Int) {
        scope.launch(glDispatcher) { JNIServo.touchDown(id, x, y, pointerId) }
    }

    fun touchMove(x: Float, y: Float, pointerId: Int) {
        scope.launch(glDispatcher) { JNIServo.touchMove(id, x, y, pointerId) }
    }

    fun touchUp(x: Float, y: Float, pointerId: Int) {
        scope.launch(glDispatcher) { JNIServo.touchUp(id, x, y, pointerId) }
    }

    fun touchCancel(x: Float, y: Float, pointerId: Int) {
        scope.launch(glDispatcher) { JNIServo.touchCancel(id, x, y, pointerId) }
    }

    fun pausePainting() {
        scope.launch(glDispatcher) { JNIServo.pausePainting(id) }
    }

    fun setExperimentalMode(enable: Boolean) {
        scope.launch(glDispatcher) { JNIServo.setExperimentalMode(id, enable) }
    }

    fun onDoFrame() {
        scope.launch(glDispatcher) { JNIServo.doFrame(id) }
    }

    private class Callbacks(
        private val scope: CoroutineScope,
        private val navigator: ServoNavigator,
        private val onImeShow: (Boolean) -> Unit,
        private val onImeHide: () -> Unit,
        private val onLoadingStateChange: (LoadingState) -> Unit,
        private val onTitleChange: (String) -> Unit,
        private val onUrlChange: (String) -> Unit,
        private val onAlert: (String) -> Unit,
        private val localNetworkRequest: (Long, String) -> Unit,
    ) : JNIServo.Callbacks {
        override fun onAlert(message: String) {
            scope.launch { onAlert.invoke(message) }
        }

        override fun onLocalNetworkRequest(id: Long, message: String) {
            scope.launch { localNetworkRequest(id, message) }
        }

        override fun onImeShow(password: Boolean) {
            scope.launch { onImeShow.invoke(password) }
        }

        override fun onImeHide() {
            scope.launch { onImeHide.invoke() }
        }

        override fun onLoadStarted() {
            scope.launch { onLoadingStateChange(LoadingState.Loading) }
        }

        override fun onLoadEnded() {
            scope.launch { onLoadingStateChange(LoadingState.Finished) }
        }

        override fun onTitleChanged(title: String) {
            scope.launch { onTitleChange(title) }
        }

        override fun onUrlChanged(url: String) {
            scope.launch { onUrlChange(url) }
        }

        override fun onHistoryChanged(canGoBack: Boolean, canGoForward: Boolean) {
            scope.launch {
                navigator.canGoBack = canGoBack
                navigator.canGoForward = canGoForward
            }
        }
    }
}

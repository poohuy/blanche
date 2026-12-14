/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
package org.blanche.browser

import android.content.Intent
import android.content.SharedPreferences
import android.os.Bundle
import android.system.ErrnoException
import android.system.Os
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.component1
import androidx.activity.result.component2
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.selectAll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SearchBar
import androidx.compose.material3.SearchBarDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfo
import androidx.compose.material3.rememberSearchBarState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.preference.PreferenceManager
import androidx.window.core.layout.WindowSizeClass
import java.io.File
import java.nio.file.Files
import kotlin.io.path.ExperimentalPathApi
import kotlin.io.path.deleteRecursively
import kotlinx.coroutines.launch
import org.blanche.webview.LoadingState
import org.blanche.webview.Servo
import org.blanche.webview.ServoNavigator

open class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val automation = this is AutomationActivity
        val launchOptions = LaunchOptions(intent, automation)
        if (automation) {
            getExternalFilesDir(null)?.let { directory ->
                try {
                    Os.setenv("HOST_FILE", directory.resolve("android_hosts").path, false)
                } catch (_: ErrnoException) {
                    android.util.Log.w("blanche", "Could not configure the test hosts file")
                }
            }
        }

        val urlTextFieldState = TextFieldState()
        val navigator = ServoNavigator()

        val historyActivityResultLauncher =
            registerForActivityResult(ActivityResultContracts.StartActivityForResult()) {
                (resultCode, data) ->
                if (resultCode == RESULT_OK && data != null) {
                    val url = ExternalNavigation.webUrl(data.getStringExtra("url"))
                    if (url != null) {
                        urlTextFieldState.edit { replace(0, length, url) }
                        navigator.navigate(urlTextFieldState.text.toString())
                    }
                }
            }

        setContent {
            BrowserContent(
                urlTextFieldState = urlTextFieldState,
                servoArgs = launchOptions.servoArgs,
                initialUrl = launchOptions.initialUrl,
                servoLog = launchOptions.servoLog,
                automation = automation,
                navigator = navigator,
                onInitializationError = { message ->
                    android.app.AlertDialog.Builder(this)
                        .setMessage(message)
                        .setPositiveButton(android.R.string.ok) { _, _ -> finish() }
                        .setOnCancelListener { finish() }
                        .show()
                },
                onHistoryMenuItemClick = {
                    historyActivityResultLauncher.launch(Intent(this, HistoryActivity::class.java))
                },
                onSettingsMenuItemClick = {
                    startActivity(Intent(this, SettingsActivity::class.java))
                },
            )
        }
    }
}

// Android checks this component's permission before constructing the Activity.
class AutomationActivity : MainActivity() {
    // The manifest runs this Activity in its own process. Recreated activities
    // share that process's profile. A new process retires the previous one.
    @OptIn(ExperimentalPathApi::class)
    override fun getFilesDir(): File = synchronized(AutomationActivity::class.java) {
        currentProfile ?: run {
            val root = Files.createDirectories(cacheDir.toPath().resolve("blanche-automation"))
            Files.newDirectoryStream(root, "session-*").use { sessions ->
                for (old in sessions) old.deleteRecursively()
            }
            Files.createTempDirectory(root, "session-").toFile().also { currentProfile = it }
        }
    }

    companion object {
        private var currentProfile: File? = null
    }
}

private class Settings(preferences: SharedPreferences) {
    var experimental = preferences.getBoolean("experimental", false)
}

@Composable
private fun BrowserContent(
    urlTextFieldState: TextFieldState,
    servoArgs: String?,
    initialUrl: String?,
    servoLog: String?,
    automation: Boolean,
    navigator: ServoNavigator,
    onInitializationError: (String) -> Unit,
    onHistoryMenuItemClick: () -> Unit,
    onSettingsMenuItemClick: () -> Unit,
) {
    val context = LocalContext.current

    val sharedPreferences = remember {
        if (automation) null else PreferenceManager.getDefaultSharedPreferences(context.applicationContext)
    }
    var experimentalModeEnabled by remember { mutableStateOf(sharedPreferences?.let { Settings(it).experimental } ?: false) }

    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) {
        experimentalModeEnabled = sharedPreferences?.let { Settings(it).experimental } ?: false
    }

    val isWindowWidthAtLeastMedium =
        currentWindowAdaptiveInfo()
            .windowSizeClass
            .isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_MEDIUM_LOWER_BOUND)

    var loadingState by remember { mutableStateOf(LoadingState.Loading) }
    val servoFocusRequester = remember { FocusRequester() }
    Scaffold(
        topBar = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (isWindowWidthAtLeastMedium) {
                    IconButton(
                        onClick = { onHistoryBackMenuItemClicked(navigator) },
                        enabled = navigator.canGoBack,
                    ) {
                        Icon(
                            painterResource(R.drawable.arrow_back),
                            stringResource(R.string.history_back),
                        )
                    }
                    IconButton(
                        onClick = { onHistoryForwardMenuItemClicked(navigator) },
                        enabled = navigator.canGoForward,
                    ) {
                        Icon(
                            painterResource(R.drawable.arrow_forward),
                            stringResource(R.string.history_forward),
                        )
                    }
                    IconButton(
                        onClick = {
                            when (loadingState) {
                                LoadingState.Loading -> onCancelMenuItemClicked(navigator)
                                LoadingState.Finished -> onRefreshMenuItemClicked(navigator)
                            }
                        },
                    ) {
                        when (loadingState) {
                            LoadingState.Loading ->
                                Icon(
                                    painterResource(R.drawable.cancel),
                                    stringResource(R.string.cancel),
                                )
                            LoadingState.Finished ->
                                Icon(
                                    painterResource(R.drawable.refresh),
                                    stringResource(R.string.refresh),
                                )
                        }
                    }
                }
                Omnibox(
                    urlTextFieldState,
                    onSearch = { search ->
                        navigator.navigate(search)
                        servoFocusRequester.requestFocus()
                    },
                    modifier = Modifier.weight(1f).padding(end = 10.dp),
                )
                if (loadingState == LoadingState.Loading) {
                    CircularProgressIndicator(
                        modifier = Modifier.padding(end = 10.dp).size(20.dp),
                    )
                }
                if (isWindowWidthAtLeastMedium) {
                    IconButton(
                        enabled = !automation,
                        onClick = onSettingsMenuItemClick,
                    ) {
                        Icon(
                            painterResource(R.drawable.settings),
                            stringResource(R.string.options),
                        )
                    }
                    IconButton(
                        enabled = !automation,
                        onClick = onHistoryMenuItemClick,
                    ) {
                        Icon(
                            painterResource(R.drawable.history),
                            stringResource(R.string.history_title),
                        )
                    }
                }
            }
        },
        bottomBar = {
            if (!isWindowWidthAtLeastMedium) {
                NavigationBar {
                    NavigationBarItem(
                        selected = false,
                        enabled = navigator.canGoBack,
                        onClick = { onHistoryBackMenuItemClicked(navigator) },
                        icon = { Icon(painterResource(R.drawable.arrow_back), null) },
                        label = { Text(stringResource(R.string.history_back)) },
                    )
                    NavigationBarItem(
                        selected = false,
                        enabled = navigator.canGoForward,
                        onClick = { onHistoryForwardMenuItemClicked(navigator) },
                        icon = { Icon(painterResource(R.drawable.arrow_forward), null) },
                        label = { Text(stringResource(R.string.history_forward)) },
                    )
                    when (loadingState) {
                        LoadingState.Loading ->
                            NavigationBarItem(
                                selected = false,
                                onClick = { onCancelMenuItemClicked(navigator) },
                                icon = { Icon(painterResource(R.drawable.cancel), null) },
                                label = { Text(stringResource(R.string.cancel)) },
                            )
                        LoadingState.Finished ->
                            NavigationBarItem(
                                selected = false,
                                onClick = { onRefreshMenuItemClicked(navigator) },
                                icon = { Icon(painterResource(R.drawable.refresh), null) },
                                label = { Text(stringResource(R.string.refresh)) },
                            )
                    }
                    NavigationBarItem(
                        selected = false,
                        enabled = !automation,
                        onClick = onSettingsMenuItemClick,
                        icon = { Icon(painterResource(R.drawable.settings), null) },
                        label = { Text(stringResource(R.string.options)) },
                    )
                    NavigationBarItem(
                        selected = false,
                        enabled = !automation,
                        onClick = onHistoryMenuItemClick,
                        icon = { Icon(painterResource(R.drawable.history), null) },
                        label = { Text(stringResource(R.string.history_title)) },
                    )
                }
            }
        },
    ) { innerPadding ->
        var title by remember { mutableStateOf<String?>(null) }
        var url by remember { mutableStateOf<String?>(null) }
        var alertMessage by remember { mutableStateOf<String?>(null) }
        Servo(
            experimentalModeEnabled = experimentalModeEnabled,
            args = servoArgs,
            initialUrl = initialUrl,
            logStr = servoLog,
            onLoadingStateChange = { loadingState = it },
            onTitleChange = { title = it },
            onUrlChange = {
                urlTextFieldState.edit { replace(0, length, it) }
                url = it
            },
            onAlert = { alertMessage = it },
            onInitializationError = onInitializationError,
            navigator = navigator,
            modifier = Modifier.padding(innerPadding).focusRequester(servoFocusRequester),
        )
        val historyManager = remember { HistoryManager(context) }
        LaunchedEffect(automation, loadingState, url, title) {
            if (!automation && loadingState == LoadingState.Finished) {
                url?.let { historyManager.addEntry(it, title) }
            }
        }
        LaunchedEffect(servoFocusRequester) { servoFocusRequester.requestFocus() }
        alertMessage?.let {
            AlertDialog(
                onDismissRequest = { alertMessage = null },
                confirmButton = {
                    TextButton(onClick = { alertMessage = null }) {
                        Text(stringResource(android.R.string.ok))
                    }
                },
                text = { Text(it) },
            )
        }
    }
}

private fun onHistoryBackMenuItemClicked(navigator: ServoNavigator) {
    navigator.back()
}

private fun onHistoryForwardMenuItemClicked(navigator: ServoNavigator) {
    navigator.forward()
}

private fun onRefreshMenuItemClicked(navigator: ServoNavigator) {
    navigator.reload()
}

private fun onCancelMenuItemClicked(navigator: ServoNavigator) {
    navigator.stop()
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Omnibox(
    textFieldState: TextFieldState,
    onSearch: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val searchBarState = rememberSearchBarState()

    SearchBar(
        state = searchBarState,
        inputField = {
            val coroutineScope = rememberCoroutineScope()

            SearchBarDefaults.InputField(
                textFieldState = textFieldState,
                searchBarState = searchBarState,
                onSearch = onSearch,
                modifier =
                    Modifier.onFocusChanged { focusState ->
                        if (focusState.isFocused) {
                            coroutineScope.launch { textFieldState.edit { selectAll() } }
                        }
                    },
                placeholder = { Text(stringResource(R.string.url_or_search)) },
            )
        },
        modifier = modifier,
    )
}

/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */
package org.blanche.browser

import android.content.Intent

internal class LaunchOptions(intent: Intent, automation: Boolean) {
    val initialUrl = if (intent.action == Intent.ACTION_VIEW) ExternalNavigation.webUrl(intent.dataString) else null
    val servoArgs = if (automation) intent.getStringExtra("servoargs") else null
    val servoLog = if (automation) intent.getStringExtra("servolog") else null
}

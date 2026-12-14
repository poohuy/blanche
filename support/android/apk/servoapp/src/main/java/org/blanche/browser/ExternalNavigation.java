/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

package org.blanche.browser;

import java.net.IDN;
import java.net.URI;
import java.net.URISyntaxException;

/** URLs an outside application can ask the browser to open. */
final class ExternalNavigation {
    private ExternalNavigation() {}

    static String webUrl(String text) {
        if (text == null) return null;
        try {
            URI uri = new URI(text);
            if (!"https".equalsIgnoreCase(uri.getScheme()) && !"http".equalsIgnoreCase(uri.getScheme())) {
                return null;
            }
            String authority = uri.getRawAuthority();
            if (authority == null || authority.indexOf('@') >= 0 || authority.indexOf('%') >= 0) return null;
            // URI only recognizes ASCII hostnames. Validate internationalized names
            // with the same server-authority parser after converting them to ASCII.
            if (uri.getHost() == null) {
                int colon = authority.indexOf(':');
                String hostname = colon < 0 ? authority : authority.substring(0, colon);
                String port = colon < 0 ? "" : authority.substring(colon);
                String ascii = IDN.toASCII(hostname, IDN.USE_STD3_ASCII_RULES);
                uri = new URI("https://" + ascii + port).parseServerAuthority();
            }
            return uri.getHost() != null && uri.getPort() <= 65535 ? text : null;
        } catch (URISyntaxException | IllegalArgumentException invalid) {
            return null;
        }
    }
}

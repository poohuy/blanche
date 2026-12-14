/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

package org.blanche.browser;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import org.junit.Test;

public class ExternalNavigationTest {
    @Test
    public void acceptsWebLinksIncludingInternationalNamesAndIpv6() {
        for (String value : new String[] {
                "https://example.org/a?q=value#section",
                "HtTp://localhost:8080/",
                "https://bücher.example:8443/café",
                "https://xn--bcher-kva.example/",
                "http://[::1]:8080/page",
                "https://example.org/path%20with%20spaces"
        }) {
            assertEquals(value, ExternalNavigation.webUrl(value));
        }
    }

    @Test
    public void rejectsOtherSchemesAndAmbiguousAuthorities() {
        for (String value : new String[] {
                null, "", "/relative", "//example.org", "https:", "https:/host",
                "data:text/plain,example", "javascript:void(0)", "file:///example",
                "content://example/document", "intent://example", "about:blank",
                "https://user@example.org", "https://user%40example.org/",
                "https://example.org:bad/", "https://example.org:65536",
                "https://example.org\\other", "https://example.org/\n",
                "https://bücher.example:bad", "https://[::1"
        }) {
            assertNull(value, ExternalNavigation.webUrl(value));
        }
    }
}

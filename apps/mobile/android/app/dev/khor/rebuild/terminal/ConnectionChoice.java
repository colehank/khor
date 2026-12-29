package dev.khor.rebuild.terminal;

import java.net.URI;
import java.net.URISyntaxException;

/** Created only from an explicit local choice, never inferred from an address. */
final class ConnectionChoice {
    final String origin, mode, bind, hint;

    private ConnectionChoice(String origin, boolean automatic) {
        this.origin = origin;
        mode = automatic ? "native_auto_direct_relay" : null;
        bind = hint = automatic ? "native-auto" : "relay";
    }

    static ConnectionChoice publicRelay(String origin, boolean automatic) {
        if (origin == null) return null;
        try {
            URI uri = new URI(origin);
            String path = uri.getRawPath();
            if (!"https".equals(uri.getScheme()) || uri.getHost() == null
                    || uri.getRawUserInfo() != null || uri.getRawQuery() != null || uri.getRawFragment() != null
                    || !"".equals(path) && !"/".equals(path) || uri.getRawAuthority().endsWith(":")
                    || uri.getPort() == 0 || uri.getPort() > 65535) return null;
            return new ConnectionChoice(origin, automatic);
        } catch (URISyntaxException invalid) {
            return null;
        }
    }
}

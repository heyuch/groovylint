package com.acme.exception

class Panic {
    static void noAuth(@I18nText String msg) { }

    @I18nText
    static String getMessage(String key) {
        return key
    }
}

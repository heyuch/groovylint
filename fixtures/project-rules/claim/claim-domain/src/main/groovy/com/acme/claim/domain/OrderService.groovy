package com.acme.claim.domain

import com.acme.exception.Panic
import com.acme.util.Texts

class OrderService {
    void submit(String yesOrNo) {
        if (yesOrNo == 'Y') {
            Panic.noAuth('Please log in')
        }
        Panic.noAuth(Panic.getMessage('order.submitted'))
        Panic.noAuth(Texts.describe(yesOrNo))
    }
}

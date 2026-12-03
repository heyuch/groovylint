package com.acme.policy.domain

import com.acme.platform.shared.PlatformModel
import com.acme.claim.domain.Claim

class Policy {
    PlatformModel platform
    Claim forbiddenPeerDomain
}

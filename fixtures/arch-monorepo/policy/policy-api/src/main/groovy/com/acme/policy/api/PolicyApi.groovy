package com.acme.policy.api

import com.acme.policy.application.PolicyApplication
import com.acme.policy.shared.PolicyModel
import com.acme.claim.domain.Claim
import com.acme.claim.shared.ClaimModel

@ApiSecurity
@ApiScope
class PolicyApi {
    PolicyApplication application
    PolicyModel ownShared
    Claim forbiddenClaimDomain
    ClaimModel allowedPeerShared
}

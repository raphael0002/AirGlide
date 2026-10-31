package app.airmouse

import android.app.Activity
import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit
import com.android.billingclient.api.AcknowledgePurchaseParams
import com.android.billingclient.api.BillingClient
import com.android.billingclient.api.BillingClient.BillingResponseCode
import com.android.billingclient.api.BillingClient.ProductType
import com.android.billingclient.api.BillingClientStateListener
import com.android.billingclient.api.BillingFlowParams
import com.android.billingclient.api.BillingResult
import com.android.billingclient.api.PendingPurchasesParams
import com.android.billingclient.api.ProductDetails
import com.android.billingclient.api.Purchase
import com.android.billingclient.api.QueryProductDetailsParams
import com.android.billingclient.api.QueryPurchasesParams
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** The one-time Pro unlock in Play Console ($7.99 lifetime, regionally priced). */
const val PRO_PRODUCT_ID = "pro_lifetime"
private const val TRIAL_DAYS = 7
private const val DAY_MS = 24L * 60 * 60 * 1000

/** What the user may use of Pro. */
sealed interface ProAccess {
    /** Bought: Pro forever on this Google account. */
    data object Owned : ProAccess

    /** In the free trial, with whole or partial days left. */
    data class Trial(val daysLeft: Int) : ProAccess

    /** Never tried: the trial can start. */
    data object TrialAvailable : ProAccess

    /** The trial is over. */
    data object Expired : ProAccess

    /** Pro features work. */
    val unlocked: Boolean get() = this is Owned || this is Trial
}

/**
 * Pro access from the purchase state and the trial start. Play has no free trials for one-time
 * products, so the 7-day trial is kept by the app and starts when the user asks for it
 *. A clock set before the trial started ends it.
 */
fun proAccess(owned: Boolean, trialStartedAtMs: Long?, nowMs: Long): ProAccess {
    if (owned) return ProAccess.Owned
    if (trialStartedAtMs == null) return ProAccess.TrialAvailable
    val elapsed = nowMs - trialStartedAtMs
    if (elapsed < 0 || elapsed >= TRIAL_DAYS * DAY_MS) return ProAccess.Expired
    return ProAccess.Trial(daysLeft = (TRIAL_DAYS - (elapsed / DAY_MS)).toInt())
}

/** The parts of a Play purchase that decide access (so the rules are testable without Play). */
data class StorePurchase(val products: List<String>, val state: State, val acknowledged: Boolean, val token: String) {
    enum class State { PURCHASED, PENDING, OTHER }
}

/** What the current purchases mean: Pro owned, a payment pending, purchases to acknowledge. */
data class PurchaseOutcome(val owned: Boolean, val pending: Boolean, val toAcknowledge: List<String>)

/** Only a completed Pro purchase unlocks Pro; Play refunds purchases not acknowledged in 3 days. */
fun evaluate(purchases: List<StorePurchase>): PurchaseOutcome {
    val pro = purchases.filter { PRO_PRODUCT_ID in it.products }
    val bought = pro.filter { it.state == StorePurchase.State.PURCHASED }
    return PurchaseOutcome(
        owned = bought.isNotEmpty(),
        pending = pro.any { it.state == StorePurchase.State.PENDING },
        toAcknowledge = bought.filterNot { it.acknowledged }.map { it.token }
    )
}

/** Pro state for the UI, kept in sync with Google Play. No security feature depends on it. */
object Pro {
    private const val PREFS = "pro"
    private const val KEY_TRIAL_STARTED = "trial_started_at"
    private const val KEY_OWNED = "owned"

    private lateinit var prefs: SharedPreferences
    private var billing: PlayBilling? = null
    private val mutableAccess = MutableStateFlow<ProAccess>(ProAccess.TrialAvailable)
    private val mutablePrice = MutableStateFlow<String?>(null)
    private val mutablePending = MutableStateFlow(false)

    /** Current access; refreshed from Play on start, after a purchase and on restore. */
    val access: StateFlow<ProAccess> = mutableAccess.asStateFlow()

    /** The localized Pro price from Play, once known. */
    val price: StateFlow<String?> = mutablePrice.asStateFlow()

    /** A purchase is waiting for payment (for example cash at a store). */
    val pending: StateFlow<Boolean> = mutablePending.asStateFlow()

    fun init(context: Context) {
        if (::prefs.isInitialized) return
        prefs = context.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        // Payments are switched off for now (owner's decision): everything is unlocked and
        // Google Play is never contacted.
        if (!BuildConfig.PAYMENTS_ENABLED) {
            mutableAccess.value = ProAccess.Owned
            return
        }
        refresh()
        billing =
            PlayBilling(context.applicationContext, ::onPurchases, { mutablePrice.value = it }).also { it.start() }
    }

    /** Starts the 7-day trial (once). */
    fun startTrial() {
        if (prefs.contains(KEY_TRIAL_STARTED)) return
        prefs.edit { putLong(KEY_TRIAL_STARTED, System.currentTimeMillis()) }
        refresh()
    }

    /** Opens Play's purchase sheet. */
    fun buy(activity: Activity) {
        billing?.buy(activity)
    }

    /** Restore Purchases: asks Play again for this account's purchases. */
    fun restore() {
        billing?.restore()
    }

    private fun onPurchases(outcome: PurchaseOutcome) {
        // A cached "owned" survives offline starts; Play's answer always replaces it.
        prefs.edit { putBoolean(KEY_OWNED, outcome.owned) }
        mutablePending.value = outcome.pending
        refresh()
    }

    private fun refresh() {
        val started = if (prefs.contains(KEY_TRIAL_STARTED)) prefs.getLong(KEY_TRIAL_STARTED, 0) else null
        mutableAccess.value = proAccess(prefs.getBoolean(KEY_OWNED, false), started, System.currentTimeMillis())
    }
}

/** Google Play Billing for the single Pro product: price, purchase, acknowledgement, restore. */
private class PlayBilling(
    context: Context,
    private val onOutcome: (PurchaseOutcome) -> Unit,
    private val onPrice: (String) -> Unit
) {
    private var product: ProductDetails? = null
    private val client: BillingClient =
        BillingClient
            .newBuilder(context)
            .setListener { result, purchases ->
                if (result.responseCode == BillingResponseCode.OK) handle(purchases.orEmpty())
            }.enablePendingPurchases(PendingPurchasesParams.newBuilder().enableOneTimeProducts().build())
            .enableAutoServiceReconnection()
            .build()

    fun start() {
        client.startConnection(
            object : BillingClientStateListener {
                override fun onBillingSetupFinished(result: BillingResult) {
                    if (result.responseCode != BillingResponseCode.OK) return
                    restore()
                    loadProduct()
                }

                // Automatic reconnection handles this.
                override fun onBillingServiceDisconnected() = Unit
            }
        )
    }

    fun restore() {
        val params = QueryPurchasesParams.newBuilder().setProductType(ProductType.INAPP).build()
        client.queryPurchasesAsync(params) { result, purchases ->
            if (result.responseCode == BillingResponseCode.OK) handle(purchases)
        }
    }

    fun buy(activity: Activity) {
        val details = product ?: return
        val offer = details.oneTimePurchaseOfferDetailsList?.firstOrNull() ?: return
        val builder = BillingFlowParams.ProductDetailsParams.newBuilder().setProductDetails(details)
        offer.offerToken?.let(builder::setOfferToken)
        val params = builder.build()
        client.launchBillingFlow(
            activity,
            BillingFlowParams.newBuilder().setProductDetailsParamsList(listOf(params)).build()
        )
    }

    private fun loadProduct() {
        val query =
            QueryProductDetailsParams
                .newBuilder()
                .setProductList(
                    listOf(
                        QueryProductDetailsParams.Product
                            .newBuilder()
                            .setProductId(PRO_PRODUCT_ID)
                            .setProductType(ProductType.INAPP)
                            .build()
                    )
                ).build()
        client.queryProductDetailsAsync(query) { result, details ->
            if (result.responseCode != BillingResponseCode.OK) return@queryProductDetailsAsync
            product = details.productDetailsList.firstOrNull()
            product
                ?.oneTimePurchaseOfferDetailsList
                ?.firstOrNull()
                ?.formattedPrice
                ?.let(onPrice)
        }
    }

    private fun handle(purchases: List<Purchase>) {
        val outcome = evaluate(purchases.map { it.toStorePurchase() })
        for (token in outcome.toAcknowledge) {
            client.acknowledgePurchase(AcknowledgePurchaseParams.newBuilder().setPurchaseToken(token).build()) { }
        }
        onOutcome(outcome)
    }

    private fun Purchase.toStorePurchase() = StorePurchase(
        products = products,
        state =
            when (purchaseState) {
                Purchase.PurchaseState.PURCHASED -> StorePurchase.State.PURCHASED
                Purchase.PurchaseState.PENDING -> StorePurchase.State.PENDING
                else -> StorePurchase.State.OTHER
            },
        acknowledged = isAcknowledged,
        token = purchaseToken
    )
}

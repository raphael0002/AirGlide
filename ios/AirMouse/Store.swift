import Foundation
import Observation
import StoreKit

/// Pro with StoreKit 2: a one-time non-consumable and a free non-consumable "7-day trial" whose
/// purchase date starts the trial (App Store Review Guideline 3.1.1 allows free trials of paid
/// unlocks this way). Transactions are JWS-verified by StoreKit; unverified ones are ignored.
@MainActor
@Observable
final class Store {
    static let proID = "app.airmouse.pro"
    static let trialID = "app.airmouse.pro.trial"

    private(set) var access: ProAccess = .trialAvailable
    private(set) var price: String?
    private var products: [String: Product] = [:]
    private var updates: Task<Void, Never>?

    func start() async {
        updates = Task { [weak self] in
            for await result in Transaction.updates {
                if case let .verified(transaction) = result { await transaction.finish() }
                await self?.refresh()
            }
        }
        if let loaded = try? await Product.products(for: [Self.proID, Self.trialID]) {
            products = Dictionary(uniqueKeysWithValues: loaded.map { ($0.id, $0) })
            price = products[Self.proID]?.displayPrice
        }
        await refresh()
    }

    func startTrial() async { await purchase(Self.trialID) }

    func buy() async { await purchase(Self.proID) }

    /// Restore Purchases.
    func restore() async {
        try? await AppStore.sync()
        await refresh()
    }

    private func purchase(_ id: String) async {
        guard let product = products[id], let result = try? await product.purchase() else { return }
        if case let .success(.verified(transaction)) = result {
            await transaction.finish()
        }
        await refresh()
    }

    private func refresh() async {
        var owned = false
        var trialStart: Date?
        for await result in Transaction.currentEntitlements {
            guard case let .verified(transaction) = result, transaction.revocationDate == nil else { continue }
            if transaction.productID == Self.proID { owned = true }
            if transaction.productID == Self.trialID { trialStart = transaction.purchaseDate }
        }
        access = ProRules.access(owned: owned, trialStartedAt: trialStart, now: .now)
    }
}

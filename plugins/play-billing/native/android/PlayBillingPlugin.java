// Google Play Billing for Scion, over version 9.2.1 of the library. It takes no decision: it turns the callbacks of
// Play into messages. When to acknowledge, whom to believe and what to give is Rust's (`scion-plugin-store`).
//
// The lines given to `method` are the table of the Rust half (`plugins/play-billing/src/lib.rs`), which is compared
// with this one when the app starts. Do not change a line here alone.
//
// There is one of it in a process, and so one BillingClient: Google warns that two answer everything twice. It has the
// application's context and outlives an activity.

package dev.scion.plugin.play_billing;

import android.app.Activity;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import com.android.billingclient.api.AccountIdentifiers;
import com.android.billingclient.api.AcknowledgePurchaseParams;
import com.android.billingclient.api.BillingClient;
import com.android.billingclient.api.BillingClient.BillingResponseCode;
import com.android.billingclient.api.BillingClient.OnPurchasesUpdatedSubResponseCode;
import com.android.billingclient.api.BillingClient.ProductType;
import com.android.billingclient.api.BillingClientStateListener;
import com.android.billingclient.api.BillingFlowParams;
import com.android.billingclient.api.BillingResult;
import com.android.billingclient.api.ConsumeParams;
import com.android.billingclient.api.GetBillingConfigParams;
import com.android.billingclient.api.InAppMessageParams;
import com.android.billingclient.api.PendingPurchasesParams;
import com.android.billingclient.api.ProductDetails;
import com.android.billingclient.api.Purchase;
import com.android.billingclient.api.PurchasesUpdatedListener;
import com.android.billingclient.api.QueryProductDetailsParams;
import com.android.billingclient.api.QueryPurchasesParams;
import com.android.billingclient.api.UnfetchedProduct;
import dev.scion.runner.ScionPlugin;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

public final class PlayBillingPlugin extends ScionPlugin implements PurchasesUpdatedListener {
    /** Makes the client. A test makes another one. */
    public interface Clients {
        BillingClient make(Context context, PurchasesUpdatedListener listener);
    }

    private interface Step<T> {
        void take(T value) throws JSONException;
    }

    private final Clients clients;
    private BillingClient client;
    /** What waits for the connection. */
    private final List<Runnable> waiting = new ArrayList<>();
    private final List<Call> waitingCalls = new ArrayList<>();
    private boolean isConnecting;
    /** The purchase whose screen is open. */
    private Call buying;
    private final List<Call> listeners = new ArrayList<>();

    public PlayBillingPlugin() {
        this((context, listener) -> BillingClient.newBuilder(context)
                .setListener(listener)
                .enablePendingPurchases(PendingPurchasesParams.newBuilder().enableOneTimeProducts().enablePrepaidPlans().build())
                .enableAutoServiceReconnection()
                .build());
    }

    public PlayBillingPlugin(Clients clients) {
        super("play-billing");
        this.clients = clients;
        method("products call one_time:text[] subscriptions:text[] -> products:json[] missing:json[]", call -> connected(call, () -> products(call)));
        method("purchase call product:text subscription:bool base_plan:text? offer_token:text? account:text? replaces:text? mode:int? -> purchases:json[]", this::purchase);
        method("owned call -> purchases:json[]", call -> connected(call, () -> owned(call)));
        method("acknowledge call token:text -> nothing", call -> {
            AcknowledgePurchaseParams params = AcknowledgePurchaseParams.newBuilder().setPurchaseToken(args(call).getString("token")).build();
            connected(call, () -> client.acknowledgePurchase(params, result -> settle(call, result)));
        });
        method("consume call token:text -> nothing", call -> {
            ConsumeParams params = ConsumeParams.newBuilder().setPurchaseToken(args(call).getString("token")).build();
            connected(call, () -> client.consumeAsync(params, (result, token) -> settle(call, result)));
        });
        method("messages call -> token:text?", call -> connected(call, () -> onScreen(call, activity -> {
            InAppMessageParams params = InAppMessageParams.newBuilder().addAllInAppMessageCategoriesToShow().build();
            BillingResult shown = client.showInAppMessages(activity, params, said -> call.pass("{\"token\":" + quote(said.getPurchaseToken()) + "}"));
            if (shown.getResponseCode() != BillingResponseCode.OK) {
                refuse(call, shown, false);
            }
        })));
        method("manage call product:text? -> nothing", call -> onScreen(call, activity -> {
            Uri.Builder page = Uri.parse("https://play.google.com/store/account/subscriptions").buildUpon();
            if (!args(call).isNull("product")) {
                page.appendQueryParameter("sku", args(call).getString("product")).appendQueryParameter("package", activity.getPackageName());
            }
            activity.startActivity(new Intent(Intent.ACTION_VIEW, page.build()));
            call.pass();
        }));
        method("supports call feature:text -> yes:bool", call -> {
            String feature = args(call).getString("feature");
            connected(call, () -> call.pass("{\"yes\":" + (client.isFeatureSupported(feature).getResponseCode() == BillingResponseCode.OK) + "}"));
        });
        method("country call -> country:text", call -> connected(call, () -> client.getBillingConfigAsync(
                GetBillingConfigParams.newBuilder().build(), (result, config) -> {
                    if (result.getResponseCode() == BillingResponseCode.OK && config != null) {
                        call.pass("{\"country\":" + quote(config.getCountryCode()) + "}");
                    } else {
                        refuse(call, result, false);
                    }
                })));
        method("events stream -> purchases:json[]", call -> {
            synchronized (this) {
                listeners.add(call);
            }
            call.onStop(() -> {
                synchronized (this) {
                    listeners.remove(call);
                }
                call.pass();
            });
        });
    }

    // ---- The connection ----

    /** Runs {@code work} once there is a connection, or ends {@code call} with why there is none. */
    private void connected(Call call, Runnable work) {
        boolean isMine;
        synchronized (this) {
            if (client == null) {
                client = clients.make(context(), this);
            }
            if (!client.isReady()) {
                waiting.add(work);
                waitingCalls.add(call);
                isMine = !isConnecting;
                isConnecting = true;
                if (!isMine) {
                    return;
                }
            } else {
                isMine = false;
            }
        }
        if (!isMine) {
            work.run();
            return;
        }
        client.startConnection(new BillingClientStateListener() {
            @Override
            public void onBillingSetupFinished(BillingResult result) {
                end(result);
            }

            @Override
            public void onBillingServiceDisconnected() {
                // The library connects again at the next call. Whoever waited for this connection must not wait for ever: nothing was
                // sent for them yet, so they can ask again.
                end(BillingResult.newBuilder().setResponseCode(BillingResponseCode.SERVICE_DISCONNECTED).build());
            }

            private void end(BillingResult result) {
                List<Runnable> work;
                List<Call> calls;
                synchronized (PlayBillingPlugin.this) {
                    isConnecting = false;
                    work = new ArrayList<>(waiting);
                    calls = new ArrayList<>(waitingCalls);
                    waiting.clear();
                    waitingCalls.clear();
                }
                for (int i = 0; i < work.size(); i++) {
                    if (result.getResponseCode() == BillingResponseCode.OK) {
                        work.get(i).run();
                    } else {
                        refuse(calls.get(i), result, false);
                    }
                }
            }
        });
    }

    // ---- Products ----

    private void products(Call call) {
        try {
            JSONObject args = args(call);
            details(call, ids(args.getJSONArray("one_time")), ProductType.INAPP, (oneTime, missing) ->
                    details(call, ids(args.getJSONArray("subscriptions")), ProductType.SUBS, (subscriptions, more) -> {
                        JSONArray found = new JSONArray();
                        for (ProductDetails product : oneTime) {
                            found.put(describe(product));
                        }
                        for (ProductDetails product : subscriptions) {
                            found.put(describe(product));
                        }
                        JSONArray unfetched = new JSONArray();
                        for (List<UnfetchedProduct> list : List.of(missing, more)) {
                            for (UnfetchedProduct product : list) {
                                unfetched.put(new JSONObject().put("id", product.getProductId()).put("why", product.getStatusCode()));
                            }
                        }
                        call.pass(new JSONObject().put("products", found).put("missing", unfetched).toString());
                    }));
        } catch (JSONException error) {
            call.fail("arguments", error.toString());
        }
    }

    private interface Details {
        void take(List<ProductDetails> found, List<UnfetchedProduct> missing) throws JSONException;
    }

    /** They are asked for each time: with old ones a purchase fails. */
    private void details(Call call, List<String> ids, String type, Details then) throws JSONException {
        if (ids.isEmpty()) {
            then.take(List.of(), List.of());
            return;
        }
        List<QueryProductDetailsParams.Product> products = new ArrayList<>();
        for (String id : ids) {
            products.add(QueryProductDetailsParams.Product.newBuilder().setProductId(id).setProductType(type).build());
        }
        client.queryProductDetailsAsync(QueryProductDetailsParams.newBuilder().setProductList(products).build(), (result, answer) -> {
            if (result.getResponseCode() != BillingResponseCode.OK) {
                refuse(call, result, false);
                return;
            }
            try {
                then.take(answer.getProductDetailsList(), answer.getUnfetchedProductList());
            } catch (JSONException error) {
                call.inconclusive("unreadable_reply", error.toString());
            }
        });
    }

    private static JSONObject describe(ProductDetails product) throws JSONException {
        JSONObject described = new JSONObject().put("id", product.getProductId()).put("subscription", ProductType.SUBS.equals(product.getProductType()))
                .put("name", product.getName()).put("description", product.getDescription());
        JSONArray offers = new JSONArray();
        ProductDetails.OneTimePurchaseOfferDetails once = product.getOneTimePurchaseOfferDetails();
        if (once != null) {
            described.put("price", price(once.getFormattedPrice(), once.getPriceAmountMicros(), once.getPriceCurrencyCode()));
        }
        if (product.getSubscriptionOfferDetails() != null) {
            for (ProductDetails.SubscriptionOfferDetails offer : product.getSubscriptionOfferDetails()) {
                JSONArray phases = new JSONArray();
                for (ProductDetails.PricingPhase phase : offer.getPricingPhases().getPricingPhaseList()) {
                    phases.put(new JSONObject().put("period", phase.getBillingPeriod()).put("times", phase.getBillingCycleCount())
                            .put("recurrence", phase.getRecurrenceMode())
                            .put("price", price(phase.getFormattedPrice(), phase.getPriceAmountMicros(), phase.getPriceCurrencyCode())));
                }
                offers.put(new JSONObject().put("id", offer.getOfferId()).put("base_plan", offer.getBasePlanId())
                        .put("token", offer.getOfferToken()).put("phases", phases));
            }
        }
        return described.put("offers", offers);
    }

    private static JSONObject price(String display, long micros, String currency) throws JSONException {
        return new JSONObject().put("display", display).put("micros", micros).put("currency", currency);
    }

    // ---- Buying ----

    private void purchase(Call call) throws JSONException {
        synchronized (this) {
            if (buying != null) {
                call.notExecuted("busy", "a purchase screen is open already");
                return;
            }
            buying = call;
        }
        // Whoever stops waiting does not close the screen. What it brings is told to the listeners.
        call.onStop(() -> release(call));
        JSONObject args = args(call);
        boolean isSubscription = args.getBoolean("subscription");
        String id = args.getString("product");
        connected(call, () -> {
            try {
                details(call, List.of(id), isSubscription ? ProductType.SUBS : ProductType.INAPP, (found, missing) -> {
                    if (found.isEmpty()) {
                        release(call);
                        call.blocked("not_for_sale", "Play has no product " + id);
                        return;
                    }
                    launch(call, found.get(0), args);
                });
            } catch (JSONException error) {
                release(call);
                call.fail("arguments", error.toString());
            }
        });
    }

    private void launch(Call call, ProductDetails product, JSONObject args) throws JSONException {
        BillingFlowParams.ProductDetailsParams.Builder item = BillingFlowParams.ProductDetailsParams.newBuilder().setProductDetails(product);
        if (args.getBoolean("subscription")) {
            String token = offer(product, text(args, "offer_token"), text(args, "base_plan"));
            if (token == null) {
                release(call);
                call.notExecuted("choose_offer", "the subscription has several plans or offers, and the order names none that is there");
                return;
            }
            item.setOfferToken(token);
        }
        BillingFlowParams.Builder flow = BillingFlowParams.newBuilder().setProductDetailsParamsList(List.of(item.build()));
        if (text(args, "account") != null) {
            flow.setObfuscatedAccountId(text(args, "account"));
        }
        if (text(args, "replaces") != null) {
            flow.setSubscriptionUpdateParams(BillingFlowParams.SubscriptionUpdateParams.newBuilder()
                    .setOldPurchaseToken(text(args, "replaces")).setSubscriptionReplacementMode(args.getInt("mode")).build());
        }
        onScreen(call, activity -> {
            BillingResult opened = client.launchBillingFlow(activity, flow.build());
            if (opened.getResponseCode() != BillingResponseCode.OK) {
                release(call);
                refuse(call, opened, false);
            }
        });
    }

    /** The token of the offer that was chosen, or of the only plan there is. It never picks between two prices. */
    private static String offer(ProductDetails product, String token, String basePlan) {
        String plain = null;
        int plans = 0;
        for (ProductDetails.SubscriptionOfferDetails offer : product.getSubscriptionOfferDetails()) {
            if (token != null && token.equals(offer.getOfferToken())) {
                return token;
            }
            if (offer.getOfferId() == null && (basePlan == null || basePlan.equals(offer.getBasePlanId()))) {
                plain = offer.getOfferToken();
                plans++;
            }
        }
        return token == null && plans == 1 ? plain : null;
    }

    @Override
    public void onPurchasesUpdated(BillingResult result, List<Purchase> purchases) {
        Call call;
        List<Call> hearing;
        synchronized (this) {
            call = buying;
            buying = null;
            hearing = new ArrayList<>(listeners);
        }
        String bought = null;
        if (result.getResponseCode() == BillingResponseCode.OK && purchases != null && !purchases.isEmpty()) {
            bought = describe(purchases);
            // Also what the open call gets. It can be something from another device, and it is given once.
            for (Call listener : hearing) {
                listener.event(bought);
            }
        }
        if (call == null) {
            return;
        }
        if (bought != null) {
            call.pass(bought);
        } else if (result.getResponseCode() == BillingResponseCode.OK) {
            call.inconclusive("no_answer", "Play said yes and named no purchase");
        } else {
            refuse(call, result, true);
        }
    }

    private synchronized void release(Call call) {
        if (buying == call) {
            buying = null;
        }
    }

    // ---- What is owned ----

    private void owned(Call call) {
        owned(call, ProductType.INAPP, once -> owned(call, ProductType.SUBS, subscriptions -> {
            List<Purchase> all = new ArrayList<>(once);
            all.addAll(subscriptions);
            call.pass(describe(all));
        }));
    }

    private void owned(Call call, String type, Step<List<Purchase>> then) {
        QueryPurchasesParams.Builder params = QueryPurchasesParams.newBuilder().setProductType(type);
        if (ProductType.SUBS.equals(type)
                && client.isFeatureSupported(BillingClient.FeatureType.INCLUDE_SUSPENDED_SUBSCRIPTIONS).getResponseCode() == BillingResponseCode.OK) {
            params.includeSuspendedSubscriptions(true);
        }
        client.queryPurchasesAsync(params.build(), (result, purchases) -> {
            if (result.getResponseCode() != BillingResponseCode.OK) {
                refuse(call, result, false);
                return;
            }
            try {
                then.take(purchases);
            } catch (JSONException error) {
                call.inconclusive("unreadable_reply", error.toString());
            }
        });
    }

    private static String describe(List<Purchase> purchases) {
        try {
            JSONArray all = new JSONArray();
            for (Purchase purchase : purchases) {
                AccountIdentifiers account = purchase.getAccountIdentifiers();
                all.put(new JSONObject()
                        .put("token", purchase.getPurchaseToken()).put("order_id", purchase.getOrderId())
                        .put("products", new JSONArray(purchase.getProducts())).put("quantity", purchase.getQuantity())
                        .put("state", purchase.getPurchaseState()).put("acknowledged", purchase.isAcknowledged())
                        .put("suspended", purchase.isSuspended()).put("auto_renewing", purchase.isAutoRenewing())
                        .put("time", purchase.getPurchaseTime()).put("account", account == null ? null : account.getObfuscatedAccountId())
                        .put("json", purchase.getOriginalJson()).put("signature", purchase.getSignature()));
            }
            return new JSONObject().put("purchases", all).toString();
        } catch (JSONException error) {
            // Not one of the messages there are, which the bridge takes for an answer that nobody can read.
            return "null";
        }
    }

    // ---- Ends ----

    private void settle(Call call, BillingResult result) {
        if (result.getResponseCode() == BillingResponseCode.OK) {
            call.pass();
        } else {
            refuse(call, result, false);
        }
    }

    /** {@code wasOpen}: the purchase screen was shown, so money may have moved whatever the code says. */
    private void refuse(Call call, BillingResult result, boolean wasOpen) {
        release(call);
        String text = result.getResponseCode() + " " + result.getDebugMessage();
        if (result.getOnPurchasesUpdatedSubResponseCode() == OnPurchasesUpdatedSubResponseCode.PAYMENT_DECLINED_DUE_TO_INSUFFICIENT_FUNDS) {
            call.fail("payment_declined", text);
            return;
        }
        switch (result.getResponseCode()) {
            case BillingResponseCode.USER_CANCELED:
                call.notExecuted("user_cancelled", text);
                break;
            case BillingResponseCode.ITEM_ALREADY_OWNED:
                call.blocked("already_owned", text);
                break;
            case BillingResponseCode.ITEM_NOT_OWNED:
                call.fail("not_found", text);
                break;
            case BillingResponseCode.BILLING_UNAVAILABLE:
                call.blocked("store_unavailable", text);
                break;
            case BillingResponseCode.FEATURE_NOT_SUPPORTED:
                call.unsupported("feature", text);
                break;
            case BillingResponseCode.ITEM_UNAVAILABLE:
                call.blocked("not_for_sale", text);
                break;
            case BillingResponseCode.DEVELOPER_ERROR:
                call.fail("developer_error", text);
                break;
            case BillingResponseCode.NETWORK_ERROR:
            case BillingResponseCode.SERVICE_UNAVAILABLE:
            case BillingResponseCode.SERVICE_DISCONNECTED:
            case BillingResponseCode.SERVICE_TIMEOUT:
                if (wasOpen) {
                    call.inconclusive("no_answer", text);
                } else {
                    call.blocked("offline", text);
                }
                break;
            default:
                if (wasOpen) {
                    call.inconclusive("no_answer", text);
                } else {
                    call.fail("play", text);
                }
        }
    }

    /** Runs {@code work} on the UI thread with the activity that is up, which is not kept. */
    private void onScreen(Call call, Step<Activity> work) {
        Activity activity = activity();
        if (activity == null || activity.isFinishing()) {
            release(call);
            call.blocked("no_activity", "there is no screen to show this on");
            return;
        }
        activity.runOnUiThread(() -> {
            try {
                work.take(activity);
            } catch (JSONException error) {
                release(call);
                call.fail("arguments", error.toString());
            }
        });
    }

    private static JSONObject args(Call call) throws JSONException {
        return new JSONObject(call.args);
    }

    private static String text(JSONObject args, String name) throws JSONException {
        return args.isNull(name) ? null : args.getString(name);
    }

    private static List<String> ids(JSONArray list) throws JSONException {
        List<String> ids = new ArrayList<>();
        for (int i = 0; i < list.length(); i++) {
            ids.add(list.getString(i));
        }
        return ids;
    }
}

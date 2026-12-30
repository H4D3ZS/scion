// RevenueCat's SDK, 11.12.0, for Scion. It turns their answers into JSON and decides nothing. The library is named in
// `scion-plugin.toml`, and an app without this plugin has none of it.
//
// Do not change a line of the table here alone: `plugins/revenuecat/src/lib.rs` has the same ones.

package dev.scion.plugin.revenuecat;

import android.app.Activity;
import com.revenuecat.purchases.CustomerInfo;
import com.revenuecat.purchases.EntitlementInfo;
import com.revenuecat.purchases.OwnershipType;
import com.revenuecat.purchases.PurchaseParams;
import com.revenuecat.purchases.Purchases;
import com.revenuecat.purchases.PurchasesConfiguration;
import com.revenuecat.purchases.PurchasesError;
import com.revenuecat.purchases.interfaces.GetStoreProductsCallback;
import com.revenuecat.purchases.interfaces.PurchaseCallback;
import com.revenuecat.purchases.interfaces.ReceiveCustomerInfoCallback;
import com.revenuecat.purchases.models.StoreProduct;
import com.revenuecat.purchases.models.StoreTransaction;
import com.revenuecat.purchases.models.Transaction;
import dev.scion.runner.ScionPlugin;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Date;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

public final class RevenuecatPlugin extends ScionPlugin {
    private interface Products {
        void take(List<StoreProduct> products) throws JSONException;
    }

    public RevenuecatPlugin() {
        super("revenuecat");
        method("configure call key:text user:text? -> nothing", call -> {
            configure(call);
            call.pass();
        });
        method("products call ids:text[] -> products:json[]", call -> {
            JSONArray ids = new JSONObject(call.args).getJSONArray("ids");
            List<String> wanted = new ArrayList<>();
            for (int i = 0; i < ids.length(); i++) {
                wanted.add(ids.getString(i));
            }
            products(call, wanted, found -> {
                JSONArray described = new JSONArray();
                for (StoreProduct product : found) {
                    described.put(describe(product));
                }
                call.pass(new JSONObject().put("products", described).toString());
            });
        });
        method("purchase call product:text -> info:json", call -> {
            String id = new JSONObject(call.args).getString("product");
            products(call, Collections.singletonList(id), found -> {
                Activity activity = activity();
                if (found.isEmpty()) {
                    call.blocked("not_for_sale", "RevenueCat did not bring the product " + id);
                } else if (activity == null || activity.isFinishing()) {
                    call.blocked("no_activity", "there is no screen to show this on");
                } else {
                    Purchases.getSharedInstance().purchase(new PurchaseParams.Builder(activity, found.get(0)).build(), new PurchaseCallback() {
                        @Override
                        public void onCompleted(StoreTransaction transaction, CustomerInfo info) {
                            pass(call, info);
                        }

                        @Override
                        public void onError(PurchasesError error, boolean userCancelled) {
                            end(call, error, true);
                        }
                    });
                }
            });
        });
        method("restore call -> info:json", call -> Purchases.getSharedInstance().restorePurchases(answering(call)));
        method("customer call -> info:json", call -> Purchases.getSharedInstance().getCustomerInfo(answering(call)));
        method("manage call -> nothing", call -> {
            Activity activity = activity();
            if (activity == null) {
                call.blocked("no_activity", "there is no screen to show this on");
                return;
            }
            Purchases.getSharedInstance().showManageSubscriptions(activity);
            call.pass();
        });
        method("events stream -> info:json", call -> {
            configure(call);
            Purchases.getSharedInstance().setUpdatedCustomerInfoListener(info -> {
                try {
                    call.event(new JSONObject().put("info", describe(info)).toString());
                } catch (JSONException error) {
                    call.fail("customer", error.toString());
                }
            });
            call.onStop(() -> {
                Purchases.getSharedInstance().removeUpdatedCustomerInfoListener();
                call.pass();
            });
        });
    }

    /** Their SDK is configured once in a process, whoever asks first. */
    private synchronized void configure(Call call) throws JSONException {
        if (Purchases.isConfigured()) {
            return;
        }
        JSONObject args = new JSONObject(call.args);
        PurchasesConfiguration.Builder with = new PurchasesConfiguration.Builder(context(), args.getString("key"));
        if (!args.isNull("user")) {
            with.appUserID(args.getString("user"));
        }
        Purchases.configure(with.build());
    }

    private void products(Call call, List<String> ids, Products then) {
        Purchases.getSharedInstance().getProducts(ids, new GetStoreProductsCallback() {
            @Override
            public void onReceived(List<StoreProduct> found) {
                try {
                    then.take(found);
                } catch (JSONException error) {
                    call.fail("products", error.toString());
                }
            }

            @Override
            public void onError(PurchasesError error) {
                end(call, error, false);
            }
        });
    }

    private static ReceiveCustomerInfoCallback answering(Call call) {
        return new ReceiveCustomerInfoCallback() {
            @Override
            public void onReceived(CustomerInfo info) {
                pass(call, info);
            }

            @Override
            public void onError(PurchasesError error) {
                end(call, error, false);
            }
        };
    }

    private static void pass(Call call, CustomerInfo info) {
        try {
            call.pass(new JSONObject().put("info", describe(info)).toString());
        } catch (JSONException error) {
            call.inconclusive("unreadable_reply", error.toString());
        }
    }

    /** After the screen was open money may have moved, whatever the code says. */
    private static void end(Call call, PurchasesError error, boolean wasOpen) {
        String text = error.getMessage();
        switch (error.getCode()) {
            case PurchaseCancelledError:
                call.notExecuted("user_cancelled", text);
                break;
            case PaymentPendingError:
                call.inconclusive("awaiting_action", text);
                break;
            case PurchaseNotAllowedError:
                call.blocked("payments_restricted", text);
                break;
            case ProductNotAvailableForPurchaseError:
                call.blocked("not_for_sale", text);
                break;
            case ProductAlreadyPurchasedError:
                call.blocked("already_owned", text);
                break;
            case InvalidCredentialsError:
            case ConfigurationError:
                call.fail("configuration", text);
                break;
            case NetworkError:
                if (!wasOpen) {
                    call.blocked("offline", text);
                    break;
                }
                call.inconclusive("no_answer", text);
                break;
            default:
                if (wasOpen) {
                    call.inconclusive("no_answer", text);
                } else {
                    call.fail("revenuecat", text);
                }
        }
    }

    private static JSONObject describe(StoreProduct product) throws JSONException {
        return new JSONObject().put("id", product.getId()).put("name", product.getName()).put("description", product.getDescription())
                .put("display", product.getPrice().getFormatted()).put("micros", product.getPrice().getAmountMicros())
                .put("currency", product.getPrice().getCurrencyCode())
                .put("period", product.getPeriod() == null ? null : product.getPeriod().getIso8601());
    }

    private static JSONObject describe(CustomerInfo info) throws JSONException {
        JSONArray held = new JSONArray();
        for (EntitlementInfo entitlement : info.getEntitlements().getAll().values()) {
            held.put(new JSONObject().put("product", entitlement.getProductIdentifier()).put("plan", entitlement.getProductPlanIdentifier())
                    .put("active", entitlement.isActive()).put("until", ms(entitlement.getExpirationDate()))
                    .put("renews", entitlement.getWillRenew()).put("unpaid", entitlement.getBillingIssueDetectedAt() != null)
                    .put("family", entitlement.getOwnershipType() == OwnershipType.FAMILY_SHARED)
                    .put("bought_at", ms(entitlement.getLatestPurchaseDate())).put("sandbox", entitlement.isSandbox()));
        }
        JSONArray bought = new JSONArray();
        for (Transaction purchase : info.getNonSubscriptionTransactions()) {
            bought.put(new JSONObject().put("id", purchase.getTransactionIdentifier()).put("product", purchase.getProductIdentifier())
                    .put("at", ms(purchase.getPurchaseDate())).put("sandbox", purchase.isSandbox()));
        }
        return new JSONObject().put("said_at", ms(info.getRequestDate())).put("entitlements", held).put("purchases", bought);
    }

    /** Nothing for a date there is none of: {@code put} leaves a {@code null} out. */
    private static Long ms(Date date) {
        return date == null ? null : date.getTime();
    }
}

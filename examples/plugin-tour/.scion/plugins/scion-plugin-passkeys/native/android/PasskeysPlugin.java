// Android half of the `passkeys` plugin. `scion plugin add passkeys` writes it, and every Scion build of the app compiles it.
//
// The options and the answers are the JSON of the WebAuthn standard, which is what servers speak. The phone asks the
// person, and it asks only for an app that the domain names in its `assetlinks.json`.
//
// Do not change a line of the table here alone: the Rust half has the same one, from the plugin catalog.

package dev.scion.plugin.passkeys;

import android.app.Activity;
import android.os.CancellationSignal;
import androidx.credentials.CreateCredentialResponse;
import androidx.credentials.CreatePublicKeyCredentialRequest;
import androidx.credentials.CreatePublicKeyCredentialResponse;
import androidx.credentials.Credential;
import androidx.credentials.CredentialManager;
import androidx.credentials.CredentialManagerCallback;
import androidx.credentials.GetCredentialRequest;
import androidx.credentials.GetCredentialResponse;
import androidx.credentials.GetPublicKeyCredentialOption;
import androidx.credentials.PublicKeyCredential;
import androidx.credentials.exceptions.CreateCredentialCancellationException;
import androidx.credentials.exceptions.CreateCredentialException;
import androidx.credentials.exceptions.CreateCredentialProviderConfigurationException;
import androidx.credentials.exceptions.GetCredentialCancellationException;
import androidx.credentials.exceptions.GetCredentialException;
import androidx.credentials.exceptions.GetCredentialProviderConfigurationException;
import androidx.credentials.exceptions.NoCredentialException;
import dev.scion.runner.ScionPlugin;
import java.util.Collections;
import org.json.JSONObject;

public final class PasskeysPlugin extends ScionPlugin {
    public PasskeysPlugin() {
        super("passkeys");
        method("register call options:json -> credential:json", this::register);
        method("authenticate call options:json -> credential:json", this::authenticate);
    }

    private Activity window(Call call) {
        Activity activity = activity();
        if (activity == null) {
            call.blocked("no_activity", "there is no window to ask over");
        }
        return activity;
    }

    private static String options(Call call) throws org.json.JSONException {
        return new JSONObject(call.args).getJSONObject("options").toString();
    }

    private void register(Call call) throws Exception {
        String options = options(call);
        Activity activity = window(call);
        if (activity == null) {
            return;
        }
        CancellationSignal stop = new CancellationSignal();
        call.onStop(stop::cancel);
        CredentialManager.create(activity).createCredentialAsync(activity, new CreatePublicKeyCredentialRequest(options), stop, activity::runOnUiThread,
                new CredentialManagerCallback<CreateCredentialResponse, CreateCredentialException>() {
                    @Override
                    public void onResult(CreateCredentialResponse made) {
                        if (made instanceof CreatePublicKeyCredentialResponse) {
                            call.pass("{\"credential\":" + ((CreatePublicKeyCredentialResponse) made).getRegistrationResponseJson() + "}");
                        } else {
                            call.inconclusive("unknown_credential", "the phone answered with something that is no passkey");
                        }
                    }

                    @Override
                    public void onError(CreateCredentialException error) {
                        String why = String.valueOf(error.getMessage());
                        if (error instanceof CreateCredentialCancellationException) {
                            call.notExecuted("cancelled", why);
                        } else if (error instanceof CreateCredentialProviderConfigurationException) {
                            call.blocked("no_provider", why);
                        } else {
                            call.fail(error.getType(), why);
                        }
                    }
                });
    }

    private void authenticate(Call call) throws Exception {
        String options = options(call);
        Activity activity = window(call);
        if (activity == null) {
            return;
        }
        CancellationSignal stop = new CancellationSignal();
        call.onStop(stop::cancel);
        GetCredentialRequest request = new GetCredentialRequest(Collections.singletonList(new GetPublicKeyCredentialOption(options)));
        CredentialManager.create(activity).getCredentialAsync(activity, request, stop, activity::runOnUiThread,
                new CredentialManagerCallback<GetCredentialResponse, GetCredentialException>() {
                    @Override
                    public void onResult(GetCredentialResponse found) {
                        Credential credential = found.getCredential();
                        if (credential instanceof PublicKeyCredential) {
                            call.pass("{\"credential\":" + ((PublicKeyCredential) credential).getAuthenticationResponseJson() + "}");
                        } else {
                            call.inconclusive("unknown_credential", "the phone answered with something that is no passkey");
                        }
                    }

                    @Override
                    public void onError(GetCredentialException error) {
                        String why = String.valueOf(error.getMessage());
                        if (error instanceof GetCredentialCancellationException) {
                            call.notExecuted("cancelled", why);
                        } else if (error instanceof NoCredentialException) {
                            call.fail("no_passkey", why);
                        } else if (error instanceof GetCredentialProviderConfigurationException) {
                            call.blocked("no_provider", why);
                        } else {
                            call.fail(error.getType(), why);
                        }
                    }
                });
    }
}

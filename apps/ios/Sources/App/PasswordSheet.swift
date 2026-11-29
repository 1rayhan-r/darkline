import SwiftUI

/// Asks for a protected document's password. "Open" is always there to press: with nothing typed
/// or a wrong password it says so under the field, which stays for another try. Nothing is kept:
/// the password goes to the core for this opening only.
struct PasswordSheet: View {
    @Bindable var prompt: PasswordPrompt
    let window: WindowModel
    @FocusState private var focused: Bool

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 20) {
                    VStack(spacing: 8) {
                        Image(systemName: "lock.doc")
                            .font(.system(size: 40))
                            .foregroundStyle(.secondary)
                            .accessibilityHidden(true)
                        Text(Strings.passwordTitle(prompt.attempt.name))
                            .font(.title3.weight(.semibold))
                            .multilineTextAlignment(.center)
                            // A long name wraps; its whole height shows (large text included).
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityAddTraits(.isHeader)
                        Text(Strings.passwordAbout)
                            .foregroundStyle(.secondary)
                            .multilineTextAlignment(.center)
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        SecureField(Strings.password, text: $prompt.password)
                            .textContentType(.password)
                            .submitLabel(.go)
                            .focused($focused)
                            .onSubmit { window.submit(prompt) }
                            .padding(.horizontal, 16)
                            .frame(minHeight: 50)
                            .background(.fill.tertiary, in: .rect(cornerRadius: 12))
                            .overlay {
                                if prompt.problem != nil {
                                    RoundedRectangle(cornerRadius: 12).strokeBorder(.red, lineWidth: 1)
                                }
                            }
                        if let problem = prompt.problem {
                            Label(problem, systemImage: "exclamationmark.circle")
                                .font(.subheadline)
                                .foregroundStyle(.red)
                                .padding(.horizontal, 4)
                        }
                    }
                    Button { window.submit(prompt) } label: {
                        // A try keeps the button's size, with a spinner for its label.
                        ZStack {
                            Text(Strings.passwordOpen).opacity(prompt.trying ? 0 : 1)
                            if prompt.trying { ProgressView().tint(Color(.systemBackground)) }
                        }
                        .frame(maxWidth: .infinity, minHeight: 34)
                        // On the accent (near-black, near-white in dark): the background's colour.
                        .foregroundStyle(Color(.systemBackground))
                    }
                    .buttonStyle(.glassProminent)
                    .controlSize(.large)
                }
                .padding(.horizontal, 24)
                .padding(.top, 8)
            }
            .scrollBounceBehavior(.basedOnSize)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(Strings.cancel) { window.cancel(prompt) }
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationSizing(.form)
        .interactiveDismissDisabled(prompt.trying)
        .onAppear { focused = true }
        .onDisappear { if window.prompt === prompt { window.cancel(prompt) } }
    }
}

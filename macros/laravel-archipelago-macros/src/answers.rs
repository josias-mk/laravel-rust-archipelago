use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Expr, FnArg, ItemFn, Meta, Token, Type};

const USAGE: &str = "`#[answers]` goes on an async function that takes the message and returns \
     `laravel::Result<Option<Answer>>`, as in `async fn grants(message: Grants)`";

pub(crate) struct Args {
    interceptors: Vec<Expr>,
    callers: Option<Vec<Expr>>,
}

impl Parse for Args {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let mut interceptors = Vec::new();
        let mut callers = None;
        for option in Punctuated::<Meta, Token![,]>::parse_terminated(input)? {
            match option {
                Meta::NameValue(option) if option.path.is_ident("callers") => match option.value {
                    Expr::Array(list) if callers.is_none() && !list.elems.is_empty() => {
                        callers = Some(list.elems.into_iter().collect());
                    }
                    value => {
                        return Err(syn::Error::new_spanned(
                            value,
                            "`callers` takes one nonempty list, as in `callers = [Service::Analytics.name()]`",
                        ));
                    }
                },
                Meta::NameValue(option) if option.path.is_ident("interceptors") => match option.value {
                    Expr::Array(list) => interceptors.extend(list.elems),
                    value => {
                        return Err(syn::Error::new_spanned(
                            value,
                            "`interceptors` takes a list, as in `interceptors = [PropagateContext]`",
                        ));
                    }
                },
                option => {
                    return Err(syn::Error::new_spanned(
                        option,
                        "unknown answers option: expected `callers = [...]` or `interceptors = [...]`",
                    ));
                }
            }
        }

        Ok(Self { interceptors, callers })
    }
}

pub(crate) fn expand(args: Args, function: ItemFn) -> syn::Result<TokenStream> {
    let signature = &function.sig;
    if signature.asyncness.is_none() || !signature.generics.params.is_empty() || signature.inputs.len() != 1 {
        return Err(syn::Error::new_spanned(signature, USAGE));
    }
    let message = match signature.inputs.first() {
        Some(FnArg::Typed(argument)) => &*argument.ty,
        _ => return Err(syn::Error::new_spanned(&signature.inputs, USAGE)),
    };
    if matches!(message, Type::Reference(_)) {
        return Err(syn::Error::new_spanned(message, USAGE));
    }

    let name = &signature.ident;
    let interceptors = &args.interceptors;
    let callers = args.callers.ok_or_else(|| {
        syn::Error::new_spanned(
            &signature.ident,
            "`#[answers]` names the services allowed to call it, as in `callers = [Service::Analytics.name()]`",
        )
    })?;

    Ok(quote! {
        #function

        ::archipelago::__private::inventory::submit! {
            ::archipelago::rpc::__Answer {
                service: <#message as ::archipelago::rpc::Message>::SERVICE,
                message: <#message as ::archipelago::rpc::Message>::NAME,
                version: <#message as ::archipelago::rpc::Message>::VERSION,
                function: || ::std::any::type_name_of_val(&#name),
                callers: || ::std::vec![#(#callers),*],
                handle: |payload| ::std::boxed::Box::pin(
                    ::archipelago::rpc::__answer::<#message, _, _>(payload, #name)
                ),
                interceptors: || ::std::vec![
                    #(::archipelago::rpc::__interceptor(#interceptors)),*
                ],
            }
        }
    })
}

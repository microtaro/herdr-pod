// Exercise calls that the intentionally offline cases can only enqueue.
use super::*;
use options::{creation_sources, group_images, item_transitions};
cases!(hc: creation_sources,group_images,item_transitions,active_mail);

fn active_mail(t: &Lab) {
    let a = t.create_bot(json!({"name":"東","takingOver":true}));
    let b = t.create_bot(json!({"name":"西","takingOver":true}));
    let from = &a["chat"];
    let to = &b["chat"];
    let run = t.call(
        "orchestration.runCreate",
        json!({"from":from,"objective":"引継ぎ"}),
    )["run"]["id"]
        .take();
    let ask=t.call("orchestration.ask",json!({"from":from,"to":to,"question":"方角を選ぶ","options":"東, 西","wait":false,"run":run,"compatibilityWindowsCommand":"orca-ide"}));
    let mid = &ask["messageId"];
    let opened = t.call(
        "orchestration.partyOpen",
        json!({"address":to,"messageIds":[mid]}),
    );
    assert_eq!(opened["chat"], *to);
    let req = t.call(
        "orchestration.ask",
        json!({"from":from,"to":to,"question":"再確認","wait":false,"manual":true,"run":run}),
    );
    let mid = &req["messageId"];
    let answer = t.call(
        "orchestration.reply",
        json!({"from":to,"run":run,"id":mid,"body":"東"}),
    );
    assert_eq!(answer["message"]["body"], "東");
    let opened = t.call(
        "bots.session.start",
        json!({"botId":a["bot"],"newChatId":"side","agent":"claude"}),
    );
    assert_ne!(opened["sessionId"], *from);
    t.reject("orchestration.send",json!({"from":from,"to":"bot:西","chat":"new","subject":"別件"}));
    let side = t.call(
        "orchestration.send",
        json!({"from":from,"to":"bot:西","chat":"new","type":"question","subject":"別件"}),
    );
    assert_ne!(side["recipientIds"][0], *to);
    t.check_db();
}

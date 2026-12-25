use hecs::{CommandBuffer, Entity, World};

use galangua_common::app::consts::*;
use galangua_common::app::game::appearance_manager::Accessor as AppearanceManagerAccessor;
use galangua_common::app::game::appearance_manager::AppearanceManager;
use galangua_common::app::game::attack_manager::Accessor as AttackManagerAccessor;
use galangua_common::app::game::attack_manager::AttackManager;
use galangua_common::app::game::formation::Formation;
use galangua_common::app::game::stage_indicator::StageIndicator;
use galangua_common::app::game::star_manager::StarManager;
use galangua_common::app::game::{CaptureState, EnemyType, FormationIndex};
use galangua_common::app::util::collision::CollBox;
use galangua_common::framework::types::Vec2I;
use galangua_common::framework::RendererTrait;
use galangua_common::util::math::{quantize_angle, round_vec};
use galangua_common::util::pad::{Pad, PadBit};

use crate::app::components::*;
use crate::app::resources::*;

use super::system_effect::*;
use super::system_enemy::*;
use super::system_owl::*;
use super::system_player::*;

pub fn update_game_controller(
    world: &World,
    game_info: &mut GameInfo,
    stage_indicator: &mut StageIndicator,
    formation: &mut Formation,
    appearance_manager: &mut AppearanceManager,
    attack_manager: &mut AttackManager,
    eneshot_spawner: &mut EneShotSpawner,
    star_manager: &mut StarManager,
    sound_queue: &mut SoundQueue,
    commands: &mut CommandBuffer,
) {
    game_info.update(
        stage_indicator, formation, appearance_manager, attack_manager,
        eneshot_spawner, star_manager, sound_queue, world, commands);
}

pub fn move_player(
    world: &World,
    pad: &Pad,
    game_info: &mut GameInfo,
    attack_manager: &mut AttackManager,
    commands: &mut CommandBuffer,
) {
    for (entity, player) in world.query::<(Entity, &mut Player)>().iter() {
        do_move_player(player, pad, entity, game_info, attack_manager, world, commands);
    }
}

pub fn fire_myshot(
    world: &World,
    pad: &Pad,
    sound_queue: &mut SoundQueue,
    commands: &mut CommandBuffer,
) {
    for (entity, player, posture) in world.query::<(Entity, &Player, &Posture)>().iter() {
        let shot_count = world.query::<&MyShot>().iter().count();
        if pad.is_trigger(PadBit::A) && shot_count < 2 && do_fire_myshot(player, posture, entity, world, commands) {
            sound_queue.push_play_se(CH_SHOT, SE_MYSHOT);
        }
    }
}

pub fn move_myshot(world: &World, commands: &mut CommandBuffer) {
    for (entity, shot) in world.query::<(Entity, &MyShot)>().iter() {
        do_move_myshot(shot, entity, world, commands);
    }
}

pub fn move_formation(formation: &mut Formation) {
    formation.update();
}

pub fn run_appearance_manager(
    world: &World,
    appearance_manager: &mut AppearanceManager,
    attack_manager: &mut AttackManager,
    formation: &mut Formation,
    game_info: &mut GameInfo,
    commands: &mut CommandBuffer,
) {
    if appearance_manager.done {
        return;
    }

    let accessor = SysAppearanceManagerAccessor(world);
    let new_borns_opt = appearance_manager.update(&accessor);
    if let Some(new_borns) = new_borns_opt {
        new_borns.into_iter().for_each(|e| {
            let sprite_name = match e.enemy_type {
                EnemyType::Bee => "gopher1",
                EnemyType::Butterfly => "dman1",
                EnemyType::Owl => "cpp11",
                EnemyType::CapturedFighter => "rustacean_captured",
            };

            let enemy = Enemy { enemy_type: e.enemy_type, formation_index: e.fi, is_formation: false };
            let posture = Posture(e.pos, 0);
            let speed = Speed(0, 0);
            let coll_rect = CollRect { offset: Vec2I::new(-6, -6), size: Vec2I::new(12, 12) };
            let drawable = SpriteDrawable { sprite_name, offset: Vec2I::new(-8, -8) };
            if e.enemy_type != EnemyType::Owl {
                let base = EnemyBase::new(Some(e.traj));
                let zako = Zako { base, state: ZakoState::Appearance };
                commands.spawn((enemy, zako, posture, speed, coll_rect, drawable));
            } else {
                let owl = create_owl(e.traj);
                commands.spawn((enemy, owl, posture, speed, coll_rect, drawable));
            }
            game_info.alive_enemy_count += 1;
        });
    }

    if appearance_manager.done {
        formation.done_appearance();
        attack_manager.set_enable(true);
    }
}

struct SysAppearanceManagerAccessor<'a>(&'a World);
impl<'a> AppearanceManagerAccessor for SysAppearanceManagerAccessor<'a> {
    fn is_stationary(&self) -> bool {
        self.0.query::<&Enemy>().iter()
            .all(|x| x.is_formation)
    }
}

pub fn run_attack_manager(
    world: &World,
    attack_manager: &mut AttackManager,
    sound_queue: &mut SoundQueue,
    game_info: &mut GameInfo,
    commands: &mut CommandBuffer,
) {
    let result = {
        let accessor = SysAttackManagerAccessor(world, game_info);
        attack_manager.update(&accessor)
    };
    if let Some((fi, capture_attack)) = result {
        let get_player_pos = || {
            world.query::<(&Player, &Posture)>().iter()
                .next()
                .map(|(_player, posture)| posture.0)
        };

        let entity_opt = world.query::<(Entity, &Enemy, Option<&Owl>)>().iter()
            .find_map(|(entity, enemy, owl)| {
                if enemy.formation_index == fi {
                    Some((entity, owl.is_some()))
                } else {
                    None
                }
            });
        if let Some((entity, is_owl)) = entity_opt {
            if is_owl {
                let player_pos = get_player_pos().unwrap();
                let mut owl = world.get::<&mut Owl>(entity).unwrap();
                let mut speed = world.get::<&mut Speed>(entity).unwrap();
                owl_start_attack(&mut owl, capture_attack, &mut speed, &player_pos, entity, sound_queue, world, commands);
                if capture_attack {
                    game_info.capture_state = CaptureState::CaptureAttacking;
                    game_info.capture_enemy_fi = fi;
                }
            } else {
                let mut zako = world.get::<&mut Zako>(entity).unwrap();
                let mut enemy = world.get::<&mut Enemy>(entity).unwrap();
                let posture = world.get::<&Posture>(entity).unwrap();
                zako_start_attack(&mut zako, &mut enemy, &posture, sound_queue);
            }
            attack_manager.put_attacker(&fi);
        }
    }
}

struct SysAttackManagerAccessor<'a>(&'a World, &'a GameInfo);
impl<'a> AttackManagerAccessor for SysAttackManagerAccessor<'a> {
    fn can_capture_attack(&self) -> bool { self.1.can_capture_attack() }
    fn captured_fighter_index(&self) -> Option<FormationIndex> {
        match self.1.capture_state {
            CaptureState::CaptureAttacking |
            CaptureState::Capturing |
            CaptureState::Captured => {
                Some(FormationIndex(self.1.capture_enemy_fi.0, self.1.capture_enemy_fi.1 - 1))
            }
            _ => None,
        }
    }
    fn is_enemy_live_at(&self, formation_index: &FormationIndex) -> bool {
        self.0.query::<&Enemy>().iter()
            .any(|enemy| enemy.formation_index == *formation_index)
    }
    fn is_enemy_formation_at(&self, formation_index: &FormationIndex) -> bool {
        self.0.query::<&Enemy>().iter()
            .find(|enemy| enemy.formation_index == *formation_index)
            .is_some_and(|enemy| enemy.is_formation)
    }
}

pub fn move_zako(
    world: &World,
    formation: &Formation,
    eneshot_spawner: &mut EneShotSpawner,
    sound_queue: &mut SoundQueue,
    game_info: &mut GameInfo,
    commands: &mut CommandBuffer,
) {
    for (entity, enemy, zako, speed) in world.query::<(Entity, &mut Enemy, &mut Zako, &mut Speed)>().iter() {
        do_move_zako(zako, entity, enemy, speed, formation, eneshot_spawner, sound_queue, game_info, world, commands);
    }
}

pub fn animate_zako(world: &World, game_info: &GameInfo) {
    for (enemy, _zako, sprite) in world.query::<(&Enemy, &Zako, &mut SpriteDrawable)>().iter() {
        do_animate_zako(enemy.enemy_type, sprite, game_info.frame_count);
    }
}

pub fn move_owl(
    world: &World,
    formation: &Formation,
    eneshot_spawner: &mut EneShotSpawner,
    sound_queue: &mut SoundQueue,
    game_info: &mut GameInfo,
    commands: &mut CommandBuffer,
) {
    for (entity, owl, speed) in world.query::<(Entity, &mut Owl, &mut Speed)>().iter() {
        do_move_owl(owl, entity, speed, formation, eneshot_spawner, sound_queue, game_info, world, commands);
    }
}

pub fn animate_owl(world: &World, game_info: &GameInfo) {
    for (owl, sprite) in world.query::<(&Owl, &mut SpriteDrawable)>().iter() {
        do_animate_owl(owl, sprite, game_info.frame_count);
    }
}

pub fn move_troops(world: &World) {
    for (entity, troops, owl) in world.query::<(Entity, &mut Troops, &mut Owl)>().iter() {
        update_troops(troops, entity, owl, world);
    }
}

pub fn move_tractor_beam(
    world: &World,
    game_info: &mut GameInfo,
    star_manager: &mut StarManager,
    attack_manager: &mut AttackManager,
    sound_queue: &mut SoundQueue,
    commands: &mut CommandBuffer,
) {
    for (entity, tractor_beam, owl, enemy) in world.query::<(Entity, &mut TractorBeam, &mut Owl, &Enemy)>().iter() {
        do_move_tractor_beam(tractor_beam, entity, owl, enemy, game_info, star_manager, attack_manager, sound_queue, world, commands);
    }
}

pub fn spawn_eneshot(world: &World, eneshot_spawner: &mut EneShotSpawner, game_info: &GameInfo, commands: &mut CommandBuffer) {
    eneshot_spawner.update(game_info, world, commands);
}

pub fn move_eneshot(world: &World, commands: &mut CommandBuffer) {
    for (entity, shot, posture) in world.query::<(Entity, &mut EneShot, &mut Posture)>().iter() {
        do_move_eneshot(shot, posture, entity, commands);
    }
}

pub fn coll_check_myshot_enemy(
    world: &World,
    star_manager: &mut StarManager,
    attack_manager: &mut AttackManager,
    eneshot_spawner: &mut EneShotSpawner,
    sound_queue: &mut SoundQueue,
    game_info: &mut GameInfo,
    commands: &mut CommandBuffer,
) {
    let mut colls: Vec<(Entity, Entity)> = Vec::new();
    for (shot_entity, shot, shot_pos, shot_coll_rect) in world.query::<(Entity, &MyShot, &Posture, &CollRect)>().iter() {
        let shot_collboxes = [
            Some(pos_to_coll_box(&shot_pos.0, shot_coll_rect)),
            shot.dual.map(|dual| pos_to_coll_box(&world.get::<&Posture>(dual).unwrap().0, shot_coll_rect)),
        ];
        let mut hit = false;
        for shot_collbox in shot_collboxes.iter().flatten() {
            for (enemy_entity, _enemy, enemy_pos, enemy_coll_rect) in world.query::<(Entity, &Enemy, &Posture, &CollRect)>().iter() {
                let enemy_collbox = CollBox { top_left: &round_vec(&enemy_pos.0) + &enemy_coll_rect.offset, size: enemy_coll_rect.size };
                if shot_collbox.check_collision(&enemy_collbox) {
                    colls.push((enemy_entity, shot.player_entity));
                    hit = true;
                    break;
                }
            }
            if hit {
                delete_myshot(shot, shot_entity, commands);
            }
        }
    }

    let mut destroyed: Vec<Entity> = Vec::new();
    for (enemy_entity, player_entity) in colls {
        if destroyed.contains(&enemy_entity) {
            continue;
        }
        let enemy_type = world.get::<&Enemy>(enemy_entity).unwrap().enemy_type;
        if set_enemy_damage(
            enemy_type, enemy_entity, 1, player_entity, star_manager, attack_manager, eneshot_spawner,
            sound_queue, game_info, world, commands)
        {
            destroyed.push(enemy_entity);
        }
    }
}

pub fn coll_check_player_enemy(
    world: &World,
    star_manager: &mut StarManager,
    appearance_manager: &mut AppearanceManager,
    attack_manager: &mut AttackManager,
    sound_queue: &mut SoundQueue,
    eneshot_spawner: &mut EneShotSpawner,
    game_info: &mut GameInfo,
    commands: &mut CommandBuffer,
) {
    let mut colls: Vec<(Entity, Vec2I, bool, Entity)> = Vec::new();
    let mut hit_enemies: Vec<Entity> = Vec::new();
    for (player_entity, player, player_pos, player_coll_rect) in world.query::<(Entity, &Player, &Posture, &CollRect)>().iter() {
        if player.state == PlayerState::Dead {
            continue;
        }
        let player_poses = [
            Some(player_pos.0),
            player.dual.map(|dual| world.get::<&Posture>(dual).unwrap().0),
        ];
        for (i, pl_pos) in player_poses.iter().flatten().enumerate() {
            let player_collbox = pos_to_coll_box(pl_pos, player_coll_rect);
            for (enemy_entity, _enemy, enemy_pos, enemy_coll_rect) in world.query::<(Entity, &Enemy, &Posture, &CollRect)>().iter() {
                if hit_enemies.contains(&enemy_entity) {
                    continue;
                }
                let enemy_collbox = CollBox { top_left: &round_vec(&enemy_pos.0) + &enemy_coll_rect.offset, size: enemy_coll_rect.size };
                if player_collbox.check_collision(&enemy_collbox) {
                    colls.push((player_entity, *pl_pos, i != 0, enemy_entity));
                    hit_enemies.push(enemy_entity);
                    break;
                }
            }
        }
    }

    for (player_entity, pl_pos, dual, enemy_entity) in colls {
        let enemy_type = world.get::<&Enemy>(enemy_entity).unwrap().enemy_type;
        set_enemy_damage(
            enemy_type, enemy_entity, 100, player_entity, star_manager, attack_manager, eneshot_spawner,
            sound_queue, game_info, world, commands);

        create_player_explosion_effect(&pl_pos, commands);

        let mut player = world.get::<&mut Player>(player_entity).unwrap();
        if player.state == PlayerState::Dead {
            continue;
        }
        set_damage_to_player(&mut player, dual, player_entity, game_info, star_manager, appearance_manager, attack_manager, sound_queue, world, commands);
    }
}

fn set_damage_to_player(
    player: &mut Player, dual: bool, entity: Entity,
    game_info: &mut GameInfo, star_manager: &mut StarManager, appearance_manager: &mut AppearanceManager,
    attack_manager: &mut AttackManager, sound_queue: &mut SoundQueue,
    world: &World, commands: &mut CommandBuffer,
) {
    let died = crash_player(player, dual, sound_queue, entity, world, commands);
    if died && game_info.capture_state != CaptureState::Recapturing {
        star_manager.set_stop(true);
    }
    game_info.crash_player(died, appearance_manager, attack_manager);
}

pub fn coll_check_player_eneshot(
    world: &World,
    star_manager: &mut StarManager,
    appearance_manager: &mut AppearanceManager,
    attack_manager: &mut AttackManager,
    sound_queue: &mut SoundQueue,
    game_info: &mut GameInfo,
    commands: &mut CommandBuffer,
) {
    let mut colls: Vec<(Entity, Vec2I, bool)> = Vec::new();
    let mut hit_shots: Vec<Entity> = Vec::new();
    for (player_entity, player, player_pos, player_coll_rect) in world.query::<(Entity, &Player, &Posture, &CollRect)>().iter() {
        if player.state == PlayerState::Dead {
            continue;
        }
        let player_poses = [
            Some(player_pos.0),
            player.dual.map(|dual| world.get::<&Posture>(dual).unwrap().0),
        ];
        for (i, pl_pos) in player_poses.iter().flatten().enumerate() {
            let player_collbox = pos_to_coll_box(pl_pos, player_coll_rect);
            for (eneshot_entity, _eneshot, eneshot_pos, eneshot_coll_rect) in world.query::<(Entity, &EneShot, &Posture, &CollRect)>().iter() {
                if hit_shots.contains(&eneshot_entity) {
                    continue;
                }
                let enemy_collbox = CollBox { top_left: &round_vec(&eneshot_pos.0) + &eneshot_coll_rect.offset, size: eneshot_coll_rect.size };
                if player_collbox.check_collision(&enemy_collbox) {
                    colls.push((player_entity, *pl_pos, i != 0));
                    hit_shots.push(eneshot_entity);
                    commands.despawn(eneshot_entity);
                    break;
                }
            }
        }
    }

    for (player_entity, pl_pos, dual) in colls {
        let mut player = world.get::<&mut Player>(player_entity).unwrap();
        if player.state == PlayerState::Dead {
            continue;
        }
        create_player_explosion_effect(&pl_pos, commands);
        set_damage_to_player(&mut player, dual, player_entity, game_info, star_manager, appearance_manager, attack_manager, sound_queue, world, commands);
    }
}

pub fn move_sequential_anime(world: &World, commands: &mut CommandBuffer) {
    for (entity, anime, drawable) in world.query::<(Entity, &mut SequentialSpriteAnime, Option<&mut SpriteDrawable>)>().iter() {
        update_seqanime(anime, drawable, entity, commands);
    }
}

pub fn recapture_fighter(world: &World, attack_manager: &mut AttackManager, game_info: &mut GameInfo, commands: &mut CommandBuffer) {
    for (entity, recaptured_fighter) in world.query::<(Entity, &mut RecapturedFighter)>().iter() {
        do_recapture_fighter(recaptured_fighter, entity, attack_manager, game_info, world, commands);
    }
}

pub fn move_star(star_manager: &mut StarManager) {
    star_manager.update();
}

pub fn draw_system(world: &World, resources: &Resources, renderer: &mut impl RendererTrait) {
    resources.star_manager.draw(renderer);

    let white = SpriteColor(255, 255, 255);
    for (posture, drawable, sprite_color_opt) in world.query::<(&Posture, &SpriteDrawable, Option<&SpriteColor>)>().iter() {
        let pos = &round_vec(&posture.0) + &drawable.offset;
        let angle = quantize_angle(posture.1, ANGLE_DIV);

        let sprite_color = sprite_color_opt.unwrap_or(&white);
        renderer.set_sprite_texture_color_mod(drawable.sprite_name, sprite_color.0, sprite_color.1, sprite_color.2);

        if angle == 0 {
            renderer.draw_sprite(drawable.sprite_name, &pos);
        } else {
            renderer.draw_sprite_rot(drawable.sprite_name, &pos, angle, None);
        }
    }

    resources.stage_indicator.draw(renderer);

    let game_info = &resources.game_info;
    if game_info.left_ship > 0 {
        let disp_count = std::cmp::min(game_info.left_ship - 1, 8);
        renderer.set_sprite_texture_color_mod("rustacean", 255, 255, 255);
        for i in 0..disp_count {
            renderer.draw_sprite("rustacean", &Vec2I::new(i as i32 * 16, HEIGHT - 16));
        }
    }

    game_info.score_holder.draw(renderer, (game_info.frame_count & 31) < 16);

    match game_info.game_state {
        GameState::StartStage => {
            renderer.set_texture_color_mod("font", 0, 255, 255);
            renderer.draw_str("font", 10 * 8, 18 * 8, &format!("STAGE {}", game_info.stage + 1));
        }
        GameState::WaitReady | GameState::WaitReady2 => {
            if game_info.left_ship > 1 || game_info.game_state == GameState::WaitReady2 {
                renderer.set_texture_color_mod("font", 0, 255, 255);
                renderer.draw_str("font", (28 - 6) / 2 * 8, 18 * 8, "READY");
            }
        }
        GameState::Captured => {
            if game_info.count < 120 {
                renderer.set_texture_color_mod("font", 255, 0, 0);
                renderer.draw_str("font", (28 - 16) / 2 * 8, 19 * 8, "FIGHTER CAPTURED");
            }
        }
        GameState::GameOver => {
            renderer.set_texture_color_mod("font", 0, 255, 255);
            renderer.draw_str("font", (28 - 8) / 2 * 8, 18 * 8, "GAME OVER");
        }
        _ => {}
    }
}

//

fn pos_to_coll_box(pos: &Vec2I, coll_rect: &CollRect) -> CollBox {
    CollBox { top_left: &round_vec(pos) + &coll_rect.offset, size: coll_rect.size }
}
